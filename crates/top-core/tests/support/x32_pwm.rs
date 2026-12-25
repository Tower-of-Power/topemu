// SPDX-License-Identifier: MPL-2.0
use super::*;

const END: u64 = 80_003;
const PERIOD: u64 = 400 * 7;

#[derive(Default)]
struct Audio(Vec<[i16; 2]>);
impl top_bus::av::AudioSink for Audio {
    fn push(&mut self, pcm: top_bus::av::PcmBatch<'_>) {
        assert_eq!(pcm.first, self.0.len() as u64);
        self.0.extend_from_slice(pcm.frames);
    }
}

pub(super) fn writers(id: u64, md: bool) -> System<S32x> {
    writers_profile::<true>(id, md)
}
pub(super) fn writers_pal(id: u64, md: bool) -> System<S32x> {
    let (boot, m) = writers_program(md);
    interrupt_machine_md_pal(id, boot, false, m)
}
pub(super) fn writers_profile<const GRID: bool>(
    id: u64,
    md: bool,
) -> System<S32xProfile<false, GRID>> {
    let (boot, m) = writers_program(md);
    interrupt_machine_md_profile::<GRID>(id, boot, false, m)
}
fn writers_program(md: bool) -> ([Box<[u8]>; 2], Vec<u8>) {
    let mut m = Vec::new();
    let mut sh = vec![(0, 0x4000, 1), (0, 0x4030, 0x100)];
    for n in 1..=4 {
        for (off, value) in [(0x34, n * 30), (0x36, n * 60)] {
            if md {
                let addr = 0x00a1_5100 + off;
                let width = u16::try_from(value).unwrap();
                if n == 3 {
                    store(&mut m, addr, width >> 8, false);
                    store(&mut m, addr + 1, width & 255, false);
                } else {
                    store(&mut m, addr, width, true);
                }
            } else {
                sh.push((0, 0x4000 + off, value));
            }
        }
    }
    if md {
        store(&mut m, 0x00a1_5132, 401, true);
        store(&mut m, 0x00a1_5130, 5, true);
    } else {
        sh.extend([(0, 0x4032, 401), (0, 0x4030, 0x105)]);
    }
    emit(&mut m, &[0x4e72, 0x2700]);
    sh.push((200, 0x401c, 0));
    (
        [
            irq_writer(&sh),
            irq_writer(&[(0, 0x4000, 1), (250, 0x401c, 0)]),
        ],
        m,
    )
}

fn dma_writer(dest: u32, chcr: u32) -> Box<[u8]> {
    let mut code = vec![0, 0, 0, 8, 6, 3, 0xf0, 0];
    let mut pool = Vec::new();
    for (addr, value, long) in [
        (0x4000, 1, false),
        (0x4032, 401, false),
        (0x4034, 9, false),
        (0x4036, 10, false),
        (0xffff_ff90, 0x0600_1000, true),
        (0xffff_ff94, dest, true),
        (0xffff_ff98, 3, true),
        (0xffff_ff9c, chcr, true),
        (0xffff_ffb0, 1, true),
        (0x4030, 0x185, false),
    ] {
        for (reg, literal) in [(1, addr), (0, value)] {
            pool.push((code.len(), literal));
            emit(&mut code, &[0xd000 | reg << 8]);
        }
        emit(&mut code, &[if long { 0x2102 } else { 0x2101 }]);
    }
    emit(&mut code, &[0xaffe, 0x0009]);
    if code.len() % 4 != 0 {
        emit(&mut code, &[9]);
    }
    for (pc, lit) in pool {
        code[pc + 1] = u8::try_from((code.len() - ((pc + 4) & !3)) / 4).unwrap();
        code.extend(u32::to_be_bytes(lit));
    }
    code.into()
}

fn dma_with(id: u64, dest: u32, chcr: u32, payload: &[u8]) -> System<S32x> {
    let mut system = interrupt_machine(
        id,
        [dma_writer(dest, chcr), irq_writer(&[(0, 0x4000, 1)])],
        false,
    );
    system.machine.sys.blocks_mut(|block| {
        if block.id().path == *b"X32 " && block.id().key == 1 {
            assert!(block.write(0x1000, payload));
        }
    });
    system
}

fn dma(id: u64) -> System<S32x> {
    // Numbered big-endian stereo pairs in the master payload.
    dma_with(
        id,
        0x2000_4034,
        0x18e1,
        &[0, 30, 0, 60, 0, 60, 0, 120, 0, 90, 0, 180],
    )
}

fn dma_word(id: u64) -> System<S32x> {
    // Channel-1 word pattern (TS=01, CHCR $14E1) targeting the Mono pulse port.
    dma_with(id, 0x2000_4038, 0x14e1, &[0, 30, 0, 60, 0, 90])
}

fn capture<X: Exec>(sys: &mut System<S32x>, exec: &mut X, at: u64, out: &mut Audio)
where
    X::Obs: crate::Rewind,
{
    let time = Time::md(at);
    assert!(
        matches!(sys.run_serial_with_sinks(exec,time,&mut sys.slot(),&mut (),out),
        crate::RunOutcome::Reached(t) if t==time)
    );
}

fn check_pcm(pulses: &[(u64, [Option<u16>; 2])], whole: &Audio) {
    let mut silent = interrupt_machine(9, [irq_writer(&[]), irq_writer(&[])], false);
    let mut md = Audio::default();
    capture(&mut silent, &mut Play, END, &mut md);
    // Both paths use PwmReconstruction to check board event delivery, width
    // conversion and mixer summation. The top-audio PWM reference test checks
    // the DSP separately against a floating-point implementation.
    let mut reconstruction = top_audio::PwmReconstruction::new(0);
    // Keep an ordinary zero stream before the first actual FIFO edge. Its
    // future timer deadline must not be installed as though enabled at zero.
    reconstruction.configure(0, 400, [0; 2], None, false);
    let mut edges = pulses.iter().peekable();
    for (i, (frame, base)) in whole.0.iter().zip(md.0).enumerate() {
        let at = i as u64 * 3 * 53_693_175 / 48_000;
        while edges.peek().is_some_and(|p| p.0 <= at) {
            let (edge, widths) = edges.next().unwrap();
            reconstruction.frame(
                *edge,
                400,
                widths.map(|w| i16::try_from(w.unwrap() + 1).unwrap()),
                false,
            );
        }
        let expansion = reconstruction.sample(at, false);
        for ch in 0..2 {
            let expected = (i64::from(base[ch]) + i64::from(expansion[ch]))
                .clamp(i64::from(i16::MIN), i64::from(i16::MAX));
            assert_eq!(i64::from(frame[ch]), expected, "PCM frame {i}");
        }
    }
}

fn check_irq(
    system: &System<S32x>,
    cut: u64,
    pulses: &[(u64, [Option<u16>; 2])],
    clears: &[(u8, u64)],
    edges: &[u64],
) {
    let last = pulses.iter().rev().find(|p| p.0 < cut).map(|p| p.0);
    let levels = [MasterSlot::MasterSh2, MasterSlot::SlaveSh2].map(|cpu| {
        let cleared = clears
            .iter()
            .filter(|(id, t)| *id == cpu as u8 && *t < cut)
            .map(|x| x.1)
            .max();
        if last.is_some() && last > cleared {
            6
        } else {
            0
        }
    });
    assert_eq!(
        system.machine.sys.slot.link.map.irq.levels(),
        levels,
        "encoder at {cut}"
    );
    // All cuts used for receiver checks are beyond the next SH clock.
    if !edges.iter().any(|e| *e < cut && cut - *e <= 7) {
        let receiver = [MasterSlot::MasterSh2, MasterSlot::SlaveSh2].map(|cpu| {
            let cleared = clears
                .iter()
                .filter(|(id, t)| *id == cpu as u8 && *t < cut)
                .map(|(_, t)| *t)
                .max();
            if last.is_some() && (cleared.is_none() || last >= cleared) {
                6
            } else {
                0
            }
        });
        assert_eq!(
            system.machine.sys.slot.island.pair.irq_levels(),
            receiver,
            "IRL at {cut}"
        );
    }
}

fn check(make: impl Fn(u64) -> System<S32x>, expected: &[[u16; 2]], dreq: bool) -> Trace {
    let mut fast = make(1);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
    let mut whole = Audio::default();
    capture(&mut fast, &mut trace, END, &mut whole);
    let pulses = &trace.obs.pulses;
    assert!(pulses.len() > expected.len());
    for (i, (at, widths)) in pulses.iter().enumerate() {
        assert_eq!(*at, pulses[0].0 + PERIOD * i as u64);
        assert_eq!(*widths, expected[i.min(expected.len() - 1)].map(Some));
    }
    let edges: Vec<_> = pulses
        .iter()
        .map(|p| p.0)
        .chain(trace.obs.applies.iter().map(|(_, a)| a.at.edge))
        .chain(trace.obs.adapter.iter().map(|e| e.3))
        .collect();
    let clears: Vec<_> = trace
        .obs
        .cycles
        .iter()
        .filter_map(|(cpu, event)| match event {
            Event::Cycle {
                addr: 0x401c,
                effect,
                ..
            } => Some((*cpu, *effect)),
            _ => None,
        })
        .collect();
    if !dreq {
        assert_eq!(clears.len(), 2);
    }
    let mut cuts: Vec<_> = pulses
        .iter()
        .take(6)
        .map(|p| p.0 + 89)
        .chain(clears.iter().flat_map(|&(_, t)| [t - 9, t + 11]))
        .collect();
    cuts.extend(trace.obs.cycles.iter().filter_map(|(_, e)| match e {
        Event::Cycle {
            addr: 0x2000_4034,
            grant,
            effect,
            ..
        } if effect - grant == 42 => Some(grant + 27),
        _ => None,
    }));
    cuts.extend([pulses[0].0 - 23, pulses[0].0 + 10]);
    cuts.retain(|t| !edges.contains(t));
    cuts.push(END);
    cuts.sort_unstable();
    cuts.dedup();
    let mut play = make(2);
    let mut exact = make(3);
    let mut one = Inspect::trace(Trace::default(), TableKind::Exact);
    one.steps = NonZeroU32::MIN;
    let (mut pa, mut ea) = (Audio::default(), Audio::default());
    let mut slot = play.slot();
    for cut in cuts {
        capture(&mut play, &mut Play, cut, &mut pa);
        capture(&mut exact, &mut one, cut, &mut ea);
        assert_eq!(hash(&mut play), hash(&mut exact), "cut {cut}");
        assert_eq!(pa.0, ea.0);
        check_irq(&play, cut, pulses, &clears, &edges);
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
    }
    assert_eq!(hash(&mut fast), hash(&mut play));
    assert_eq!(whole.0, pa.0);
    check_pcm(pulses, &whole);
    assert_eq!(pulses, &one.obs.pulses);
    assert_eq!(trace.obs.adapter, one.obs.adapter);
    assert_eq!(trace.obs.applies, one.obs.applies);
    let pins = trace
        .obs
        .dreq_transitions(MasterSlot::MasterDmac, top_bus::DreqChannel::Dreq1);
    let expected_pins: Vec<_> = pulses
        .iter()
        .filter(|_| dreq)
        .flat_map(|p| [(p.0 + 7, true), (p.0 + 14, false)])
        .filter(|p| p.0 < END)
        .collect();
    assert_eq!(pins, expected_pins);
    trace.obs
}

#[test]
fn live_pwm_numbered_stereo_overflow_and_hold() {
    for md in [true, false] {
        check(
            |id| writers(id, md),
            &[[59, 119], [89, 179], [119, 239]],
            false,
        );
    }
}
#[test]
fn live_pwm_channel_one_stereo() {
    check(dma, &[[8, 9], [29, 59], [59, 119], [89, 179]], true);
}

#[test]
fn live_pwm_channel_one_word() {
    let trace = check(dma_word, &[[8, 9], [29, 29], [59, 59], [89, 89]], true);
    let writes: Vec<_> = trace
        .cycles
        .iter()
        .filter_map(|&(master, event)| match event {
            Event::Cycle {
                kind: CycleKind::Write,
                addr: 0x2000_4038,
                grant,
                effect,
                data,
                ..
            } if master == MasterSlot::MasterDmac as u8 => Some((effect - grant, data)),
            _ => None,
        })
        .collect();
    assert_eq!(writes, [(21, 30), (21, 60), (21, 90)]);
}

fn edge_status_reader(cycle: u16) -> Box<[u8]> {
    let mut code = vec![0, 0, 0, 8, 6, 3, 0xf0, 0];
    let mut pool = Vec::new();
    let load = |code: &mut Vec<u8>, pool: &mut Vec<_>, reg: u16, value: u32| {
        pool.push((code.len(), value));
        emit(code, &[0xd000 | reg << 8]);
    };
    for (addr, value) in [
        (0x4032, u32::from(cycle)),
        (0x4034, 10),
        (0x4034, 20),
        (0x4034, 30),
        (0x4030, 0x0105),
    ] {
        load(&mut code, &mut pool, 1, addr);
        load(&mut code, &mut pool, 0, value);
        emit(&mut code, &[0x2101]);
    }
    load(&mut code, &mut pool, 1, 0x4034);
    for _ in 0..24 {
        emit(&mut code, &[0x6010]); // MOV.B @R1,R0
    }
    emit(&mut code, &[0x001b, 0x0009]); // SLEEP; NOP
    if code.len() & 3 != 0 {
        emit(&mut code, &[0x0009]);
    }
    for (pc, literal) in pool {
        code[pc + 1] = u8::try_from((code.len() - ((pc + 4) & !3)) / 4).unwrap();
        code.extend(literal.to_be_bytes());
    }
    code.into()
}

#[test]
fn live_pwm_status_read_on_period_edge_sees_pre_pop_occupancy() {
    let mut hit = false;
    for cycle in 15..=40 {
        let mut md = Vec::new();
        emit(&mut md, &[0x4e72, 0x2700]);
        let mut sys =
            interrupt_machine_md(1, [edge_status_reader(cycle), irq_writer(&[])], false, md);
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        run(&mut sys, &mut trace, 4_000);
        let edge = trace.obs.pulses[0].0;
        let reads: Vec<_> = trace
            .obs
            .cycles
            .iter()
            .filter_map(|&(_, event)| match event {
                Event::Cycle {
                    addr: 0x4034,
                    kind: CycleKind::Read,
                    effect,
                    data,
                    ..
                } => Some((effect, data)),
                _ => None,
            })
            .collect();
        if let Some(&(_, data)) = reads.iter().find(|&&(effect, _)| effect == edge) {
            assert_eq!(
                data, 0x80,
                "cycle {cycle}: edge read at {edge} must report pre-pop FULL"
            );
            assert!(
                reads
                    .iter()
                    .any(|&(effect, value)| effect > edge && value == 0),
                "cycle {cycle}: a later read must observe FULL cleared after the pop"
            );
            hit = true;
            break;
        }
    }
    assert!(
        hit,
        "no tested cycle placed a status read on the period edge"
    );
}

#[test]
fn live_z80_reads_pwm_status_and_control() {
    // Bank 0x142 selects $A10000..$A17FFF. Read Cycle ($A15132/$33) and
    // Left/Right/Mono status ($A15134/$36/$38) into Z80 RAM $0100..$0105.
    let mut z80 = Vec::new();
    for (i, addr) in [0xd132u16, 0xd133, 0xd134, 0xd136, 0xd138]
        .into_iter()
        .enumerate()
    {
        let [lo, hi] = addr.to_le_bytes();
        z80.extend([0x3a, lo, hi, 0x32, u8::try_from(i).unwrap(), 0x01]);
    }
    let make = |id| {
        let mut md = Vec::new();
        store(&mut md, 0xa1_5132, 0x0123, true);
        for word in [10, 20, 30] {
            store(&mut md, 0xa1_5134, word, true);
        }
        emit(&mut md, &z80_bank_writer(0x142, &z80));
        interrupt_machine_md(id, [irq_writer(&[]), irq_writer(&[])], false, md)
    };
    let end = 80_000;
    let mut exact = make(1);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    trace.steps = NonZeroU32::MIN;
    run(&mut exact, &mut trace, end);
    assert_eq!(
        &exact.machine.sys.md.sound_ram()[0x100..0x105],
        &[0x01, 0x23, 0x80, 0x40, 0x80]
    );
    let z80_reads: Vec<_> = trace
        .obs
        .applies
        .iter()
        .filter_map(|&(storage, apply)| {
            (storage == Storage::X32AdapterControl as u16
                && apply.source == top_bus::SourceId::Master(MasterSlot::Z80 as u8))
            .then_some((apply.addr, apply.at.edge, apply.sampled))
        })
        .collect();
    assert_eq!(
        z80_reads
            .iter()
            .map(|&(addr, _, data)| (addr, data))
            .collect::<Vec<_>>(),
        [
            (0xd132, 0x01),
            (0xd133, 0x23),
            (0xd134, 0x80),
            (0xd136, 0x40),
            (0xd138, 0x80),
        ]
    );
    let mut play = make(2);
    let mut slot = play.slot();
    let mut cuts: Vec<_> = z80_reads
        .iter()
        .flat_map(|&(_, edge, _)| [edge - 100, edge - 45, edge - 1, edge, edge + 1])
        .collect();
    cuts.push(end);
    cuts.sort_unstable();
    cuts.dedup();
    for cut in cuts {
        run(&mut play, &mut Play, cut);
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
    }
    assert_eq!(hash(&mut play), hash(&mut exact));
}

#[test]
fn live_vdp_dma_reads_pwm_status_and_control() {
    let make = |id| {
        let mut md = Vec::new();
        store(&mut md, 0xa1_5132, 0x0123, true);
        for word in [10, 20, 30] {
            store(&mut md, 0xa1_5134, word, true);
        }
        // Enable VDP DMA from $A15132 (word address $50A899), 4 words into
        // VRAM $0000: Cycle ($A15132), Left ($A15134), Right ($A15136), Mono ($A15138).
        for value in [
            0x8114u16, 0x8f02, 0x9304, 0x9400, 0x9599, 0x96a8, 0x9750, 0x4000, 0x0080,
        ] {
            store(&mut md, 0xc0_0004, value, true);
        }
        emit(&mut md, &[0x60fe]);
        interrupt_machine_md(id, [irq_writer(&[]), irq_writer(&[])], false, md)
    };
    let end = 20_000;
    let mut exact = make(1);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    trace.steps = NonZeroU32::MIN;
    run(&mut exact, &mut trace, end);
    let mut vram = [0u8; 8];
    exact.machine.sys.md.blocks(|block| {
        if block.id().path == *b"VDP " && block.id().key == 1 {
            vram.copy_from_slice(&block.bytes()[..8]);
        }
    });
    let words: [u16; 4] =
        core::array::from_fn(|i| u16::from_le_bytes([vram[2 * i], vram[2 * i + 1]]));
    assert_eq!(words, [0x0123, 0x8000, 0x4000, 0x8000]);
    let dma_reads: Vec<_> = trace
        .obs
        .applies
        .iter()
        .filter_map(|&(storage, apply)| {
            (storage == Storage::X32AdapterControl as u16
                && apply.source == top_bus::SourceId::Master(MasterSlot::MdVdpDma as u8))
            .then_some((apply.addr, apply.at.edge, apply.sampled))
        })
        .collect();
    assert_eq!(
        dma_reads
            .iter()
            .map(|&(addr, _, data)| (addr, data))
            .collect::<Vec<_>>(),
        [
            (0xa1_5132, 0x0123),
            (0xa1_5134, 0x8000),
            (0xa1_5136, 0x4000),
            (0xa1_5138, 0x8000),
        ]
    );
    let mut play = make(2);
    let mut slot = play.slot();
    let mut cuts: Vec<_> = dma_reads
        .iter()
        .flat_map(|&(_, edge, _)| [edge - 10, edge - 1, edge, edge + 1])
        .collect();
    cuts.push(end);
    cuts.sort_unstable();
    cuts.dedup();
    for cut in cuts {
        run(&mut play, &mut Play, cut);
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
    }
    assert_eq!(hash(&mut play), hash(&mut exact));
}

// Single-source (ares), reference 603. A real synthetic SH-2 writes the offset-binary
// centre once, then sleeps. Empty FIFOs hold it without emitting a carrier.
#[test]
fn synthetic_sh2_midpoint_underrun_is_silent_after_dc_settles() {
    let sleepy = |writes: &[(usize, u32, u32)]| {
        let mut code = irq_writer(writes);
        let end = code
            .windows(4)
            .position(|w| w == [0xaf, 0xfe, 0, 9])
            .unwrap();
        code[end..end + 2].copy_from_slice(&0x001bu16.to_be_bytes());
        code
    };
    let mut md = Vec::new();
    emit(&mut md, &[0x4e72, 0x2700]);
    let mut sys = interrupt_machine_md(
        1,
        [
            sleepy(&[(0, 0x4032, 1047), (0, 0x4038, 524), (0, 0x4030, 5)]),
            sleepy(&[]),
        ],
        false,
        md,
    );
    sys.set_audio_mix(top_audio::MdAudioMix {
        fm_percent: 0,
        psg_percent: 0,
        ..top_audio::MdAudioMix::VA3
    });
    let mut out = Audio::default();
    let end = 20_100 * 1046 * 7;
    let mut at = 0;
    while at < end {
        at = (at + 2_000_003).min(end);
        capture(&mut sys, &mut Play, at, &mut out);
    }
    assert_eq!(sys.machine.sys.slot.island.pwm.occupancy(), [0; 2]);
    assert_eq!(sys.inspect_32x().pwm.held, [524; 2]);
    assert!(out.0.iter().take(1000).any(|s| s[0] != 0));
    assert!(out.0.iter().rev().take(100).all(|s| *s == [0; 2]));
}

#[test]
fn sound_rig_pwm_matches_core_atomic_strobes() {
    for pal in [false, true] {
        sound_rig_pwm_matches_core_atomic_strobes_region(pal);
    }
}

fn sound_rig_pwm_matches_core_atomic_strobes_region(pal: bool) {
    use top_sound_rig::expansion::{PwmFeed, PwmPort};

    let mut system = if pal {
        writers_pal(1, false)
    } else {
        writers(1, false)
    };
    system.set_audio_mix(top_audio::MdAudioMix {
        fm_percent: 0,
        psg_percent: 0,
        ..top_audio::MdAudioMix::VA3
    });
    let mut obs = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut audio = Audio::default();
    capture(&mut system, &mut obs, END, &mut audio);

    let mut writes: Vec<_> = obs
        .obs
        .cycles
        .iter()
        .filter_map(|&(_, event)| {
            let Event::Cycle {
                kind: CycleKind::Write,
                addr,
                data,
                effect,
                ..
            } = event
            else {
                return None;
            };
            let port = match addr & !0x2000_0000 {
                0x4030 => PwmPort::Control,
                0x4032 => PwmPort::Cycle,
                0x4034 => PwmPort::Left,
                0x4036 => PwmPort::Right,
                0x4038 => PwmPort::Mono,
                _ => return None,
            };
            Some((effect, port, u16::try_from(data).unwrap()))
        })
        .collect();
    writes.sort_by_key(|&(at, _, _)| at);
    assert_eq!(writes.len(), 11);
    let mut writes = writes.into_iter().peekable();
    let mut feed = PwmFeed::new(pal);
    assert!(audio.0.iter().any(|&[left, right]| left != right));
    for (index, frame) in audio.0.into_iter().enumerate() {
        let at = top_sound_rig::sample_tick(index as u64, pal);
        while writes.peek().is_some_and(|&(edge, _, _)| edge <= at) {
            let (edge, port, value) = writes.next().unwrap();
            feed.write_word(edge, port, value, false);
        }
        assert_eq!(
            top_audio::MdMixer::mix_expansion([0; 2], feed.sample(at)),
            frame,
            "pal={pal} frame {index}"
        );
    }
    assert!(writes.next().is_none());
}

#[test]
fn topsound_32x_package_matches_pwm_words_and_audio() {
    use top_music::{Expansion, compiler, rom};
    use top_sound_rig::expansion::{PwmFeed, PwmPort};

    let mut song = crate::topsound_expansion::music(Expansion::X32);
    song.subsongs[0].patterns[10]
        .get_mut(&top_music::Id(0))
        .unwrap()
        .truncate(1);
    let package = rom::package::export(&song, 0, None, compiler::Options::default()).unwrap();
    let file = |name| {
        package
            .iter()
            .find(|(path, _)| *path == name)
            .unwrap()
            .1
            .as_ref()
    };
    let player = file("pwm-player.bin");
    let payload = file("pwm-data.bin");

    // Authored boot stub: load the SDRAM pointer in R4 and call the packaged
    // SH-2 player. Park after its one-shot stream returns.
    let mut sh = vec![0, 0, 0, 8, 0x06, 3, 0xf0, 0];
    emit(&mut sh, &[0xd402, 0xb005, 0x0009, 0x001b, 0xaffe, 0x0009]);
    sh.extend(0x2600_1000u32.to_be_bytes());
    sh.extend(player);
    // BSR ready, BSR start, then STOP. Both routines are the package binaries.
    let mut md = Vec::new();
    emit(&mut md, &[0x6106, 0x6110, 0x4e72, 0x2700]);
    md.extend(file("pwm-host.bin"));

    let slave = vec![0, 0, 0, 8, 0x06, 3, 0xf0, 0, 0, 0x1b];
    let mut core = interrupt_machine_md(1, [sh.into(), slave.into()], false, md);
    core.machine.sys.blocks_mut(|block| {
        if block.id().path == *b"X32 " && block.id().key == 1 {
            assert!(block.write(0x1000, payload));
        }
    });
    core.set_audio_mix(top_audio::MdAudioMix {
        fm_percent: 0,
        psg_percent: 0,
        ..top_audio::MdAudioMix::VA3
    });
    let mut trace = Inspect::trace(PackageTrace::default(), TableKind::Exact);
    let mut audio = Audio::default();
    capture(&mut core, &mut trace, 2_900_000, &mut audio);
    let writes = topsound_pwm_trace(&trace.obs.0);

    // Expected writes are derived from the compiled event stream, not by
    // reading the payload back: an encoder bug such as swapping the L/R
    // widths in `pwm-data.bin` must not be able to pass circularly.
    let compiled = compiler::compile(&song, 0, compiler::Options::default()).unwrap();
    assert!(compiled.driver.loop_tick().is_none(), "one-shot fixture");
    let expected = expected_pwm_writes(&compiled, song.render_profile.field_ticks());
    let data: Vec<_> = writes
        .iter()
        .filter_map(|&(_, port, word)| {
            matches!(port, PwmPort::Left | PwmPort::Right | PwmPort::Mono).then_some((port, word))
        })
        .collect();
    let view = core.inspect_32x();
    assert_eq!(
        data.len(),
        expected.len(),
        "PWM write count. COMM={:?}, SH-2 PC={:#x}, PWM control={:#x}",
        &view.comm[..2],
        view.sh[0].regs.pc,
        view.pwm.control
    );
    for (index, (got, wanted)) in data.into_iter().zip(expected).enumerate() {
        assert_eq!(got, wanted, "PWM write {index}");
    }
    let mut feed = PwmFeed::new(false);
    let mut writes = writes.into_iter().peekable();
    assert!(audio.0.iter().any(|&[left, right]| left != right));
    for (index, frame) in audio.0.into_iter().enumerate() {
        let grid = top_sound_rig::sample_tick(index as u64, false);
        while writes.peek().is_some_and(|&(edge, _, _)| edge <= grid) {
            let (edge, port, value) = writes.next().unwrap();
            feed.write_word(edge, port, value, false);
        }
        assert_eq!(
            top_audio::MdMixer::mix_expansion([0; 2], feed.sample(grid)),
            frame,
            "frame {index}"
        );
    }
}

/// Stereo pairs and the loop pair index derived from the compiled events:
/// events sharing a tick form one pair, a mono event fills both channels,
/// and the loop starts at the first pair at or after the loop field.
fn expected_pwm_pairs(
    compiled: &top_music::compiler::Compiled,
    field_ticks: u64,
) -> (Vec<[u16; 2]>, Option<usize>, u16) {
    use top_sound_rig::{MdWrite, expansion::PwmPort};
    let loop_start = compiled
        .driver
        .loop_tick()
        .map(|field| field as u64 * field_ticks);
    let mut cycle = 0u16;
    let mut pairs: Vec<[u16; 2]> = Vec::new();
    let mut at_tick: Option<u64> = None;
    let mut loop_pair = None;
    for event in compiled.events.as_slice() {
        let MdWrite::Pwm { port, value } = event.write else {
            continue;
        };
        match port {
            PwmPort::Cycle => {
                cycle = value;
                continue;
            }
            PwmPort::Control => continue,
            _ => {}
        }
        if at_tick != Some(event.tick) {
            if loop_start.is_some_and(|start| event.tick >= start) {
                loop_pair.get_or_insert(pairs.len());
            }
            pairs.push([0; 2]);
            at_tick = Some(event.tick);
        }
        let pair = pairs.last_mut().expect("pair for this tick");
        match port {
            PwmPort::Left => pair[0] = value,
            PwmPort::Right => pair[1] = value,
            PwmPort::Mono => *pair = [value; 2],
            PwmPort::Control | PwmPort::Cycle => unreachable!(),
        }
    }
    let idle = ((cycle - 1) / 2).min(1023) + 1;
    (pairs, loop_pair, idle)
}

fn pwm_writes(
    pairs: &[[u16; 2]],
    idle: Option<u16>,
) -> Vec<(top_sound_rig::expansion::PwmPort, u16)> {
    use top_sound_rig::expansion::PwmPort;
    pairs
        .iter()
        .flat_map(|&[left, right]| [(PwmPort::Left, left), (PwmPort::Right, right)])
        .chain(idle.map(|value| (PwmPort::Mono, value)))
        .collect()
}

fn expected_pwm_writes(
    compiled: &top_music::compiler::Compiled,
    field_ticks: u64,
) -> Vec<(top_sound_rig::expansion::PwmPort, u16)> {
    let (pairs, loop_pair, idle) = expected_pwm_pairs(compiled, field_ticks);
    pwm_writes(&pairs, loop_pair.is_none().then_some(idle))
}

#[test]
#[allow(clippy::too_many_lines)] // One staged package capture and replay comparison.
fn topsound_32x_looping_package_repeats_pwm_pairs() {
    use top_music::{Expansion, Id, compiler, rom};
    use top_sound_rig::expansion::{PwmFeed, PwmPort};

    // Two one-row orders (`PWM L` intro, `PWM R` with `B01` loop): the
    // one-shot sample lets the voice return to idle by pass 2 so compilation
    // stops cleanly after three fields with distinct intro and loop pairs.
    let mut song = crate::topsound_expansion::music_looping(Expansion::X32);
    for pat_id in [Id(0), Id(1)] {
        for channel in &mut song.subsongs[0].patterns {
            channel.get_mut(&pat_id).unwrap().truncate(1);
        }
    }
    song.subsongs[0].patterns[11].get_mut(&Id(1)).unwrap()[0].effects[0] =
        Some(top_music::Effect {
            command: 0xb,
            value: 1,
        });
    song.samples.get_mut(&Id(0xf0)).unwrap().loop_bounds = None;
    let compiled = compiler::compile(&song, 0, compiler::Options::default()).unwrap();
    let loop_tick = compiled.driver.loop_tick().expect("looping fixture");
    assert!(loop_tick > 0, "loop starts after the intro pass");
    let (pairs, loop_pair, _) = expected_pwm_pairs(&compiled, song.render_profile.field_ticks());
    let loop_pair = loop_pair.expect("loop pair derived from events");
    assert!(loop_pair > 0 && loop_pair < pairs.len());
    let loop_segment = &pairs[loop_pair..];
    assert!(
        !loop_segment.is_empty(),
        "loop segment must carry PWM pairs"
    );
    let cmp_len = loop_segment.len().min(pairs.len());
    assert_ne!(
        &pairs[..cmp_len],
        &loop_segment[..cmp_len],
        "loop segment must differ from intro so resetting to payload start cannot pass"
    );

    let package = rom::package::export(&song, 0, None, compiler::Options::default()).unwrap();
    let file = |name| {
        package
            .iter()
            .find(|(path, _)| *path == name)
            .unwrap()
            .1
            .as_ref()
    };
    let player = file("pwm-player.bin");
    let payload = file("pwm-data.bin");
    // The payload header must carry a real loop offset, not the one-shot
    // all-ones marker, and it must point at the derived loop pair.
    let loop_offset = u32::from_be_bytes(payload[8..12].try_into().unwrap());
    assert_ne!(loop_offset, u32::MAX, "looping payload loop offset");
    assert_eq!(loop_offset, 12 + 4 * u32::try_from(loop_pair).unwrap());

    let mut sh = vec![0, 0, 0, 8, 0x06, 3, 0xf0, 0];
    emit(&mut sh, &[0xd402, 0xb005, 0x0009, 0x001b, 0xaffe, 0x0009]);
    sh.extend(0x2600_1000u32.to_be_bytes());
    sh.extend(player);
    // Park the MD host and the slave in spin loops rather than STOP/SLEEP;
    // the SH-2 `bra -4` (`0xaffe`) needs a trailing `nop` (`0x0009`) in its
    // delay slot so it does not fault and walk `r15` across SDRAM.
    let mut md = Vec::new();
    emit(&mut md, &[0x6106, 0x6110, 0x60fe, 0x4e71]);
    md.extend(file("pwm-host.bin"));
    let slave = vec![0, 0, 0, 8, 0x06, 3, 0xf0, 0, 0xaf, 0xfe, 0x00, 0x09];
    let mut core = interrupt_machine_md(1, [sh.into(), slave.into()], false, md);
    core.machine.sys.blocks_mut(|block| {
        if block.id().path == *b"X32 " && block.id().key == 1 {
            assert!(block.write(0x1000, payload));
        }
    });
    core.set_audio_mix(top_audio::MdAudioMix {
        fm_percent: 0,
        psg_percent: 0,
        ..top_audio::MdAudioMix::VA3
    });
    let mut repeated = pairs.clone();
    repeated.extend_from_slice(loop_segment);
    repeated.extend_from_slice(loop_segment);
    let expected = pwm_writes(&repeated, None);
    // Cover startup/handshake, the full initial stream and two complete loop
    // replays so the test verifies the entire loop body rather than a prefix.
    let end = (repeated.len() as u64 + 32) * 21_000;
    let mut trace = Inspect::trace(PackageTrace::default(), TableKind::Exact);
    let mut audio = Audio::default();
    capture(&mut core, &mut trace, end, &mut audio);
    let writes = topsound_pwm_trace(&trace.obs.0);
    let data: Vec<_> = writes
        .iter()
        .filter_map(|&(_, port, word)| {
            matches!(port, PwmPort::Left | PwmPort::Right | PwmPort::Mono).then_some((port, word))
        })
        .collect();
    assert!(
        data.len() >= expected.len(),
        "looping player emitted only {} of {} expected writes (pairs={}, loop_pair={loop_pair})",
        data.len(),
        expected.len(),
        pairs.len(),
    );
    assert!(
        !data.iter().any(|&(port, _)| port == PwmPort::Mono),
        "looping player must not push the one-shot idle mono word"
    );
    let mismatch = data[..expected.len()]
        .iter()
        .zip(&expected)
        .position(|(got, wanted)| got != wanted);
    if let Some(index) = mismatch {
        std::eprintln!(
            "actual[{}..{}]={:?} expected={:?}",
            index.saturating_sub(6),
            index + 6,
            &data[index.saturating_sub(6)..(index + 6).min(data.len())],
            &expected[index.saturating_sub(6)..(index + 6).min(expected.len())],
        );
    }
    assert_eq!(
        mismatch,
        None,
        "PWM write mismatch at {mismatch:?} (pairs={}, loop_pair={loop_pair}, writes={}): \
         got {:?}, expected {:?}",
        pairs.len(),
        data.len(),
        mismatch.map(|index| data[index]),
        mismatch.map(|index| expected[index]),
    );
    let mut feed = PwmFeed::new(false);
    let mut writes = writes.into_iter().peekable();
    assert!(audio.0.iter().any(|&[left, right]| left != right));
    for (index, frame) in audio.0.into_iter().enumerate() {
        let grid = top_sound_rig::sample_tick(index as u64, false);
        while writes.peek().is_some_and(|&(edge, _, _)| edge <= grid) {
            let (edge, port, value) = writes.next().unwrap();
            feed.write_word(edge, port, value, false);
        }
        assert_eq!(
            top_audio::MdMixer::mix_expansion([0; 2], feed.sample(grid)),
            frame,
            "frame {index}"
        );
    }
}

#[derive(Default)]
struct PackageTrace(Vec<Event>);

impl crate::Rewind for PackageTrace {
    type Mark = usize;

    fn mark(&mut self) -> usize {
        self.0.len()
    }

    fn rewind(&mut self, mark: &usize) {
        self.0.truncate(*mark);
    }
}

impl Observer for PackageTrace {
    const ENABLED: bool = true;
    type Reason = Infallible;

    fn event(&mut self, _: u8, event: &Event) {
        if matches!(event, Event::Cycle { kind: CycleKind::Write, addr, .. }
            if (0x4030..=0x4038).contains(&(addr & !0x2000_0000)))
        {
            self.0.push(*event);
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &top_bus::ProbeEvent, _: bool) -> top_bus::Flow<Self::Reason> {
        top_bus::Flow::Continue
    }
}

fn topsound_pwm_trace(cycles: &[Event]) -> Vec<(u64, top_sound_rig::expansion::PwmPort, u16)> {
    use top_sound_rig::expansion::PwmPort;
    let mut events: Vec<_> = cycles
        .iter()
        .filter_map(|&event| {
            let Event::Cycle {
                kind: CycleKind::Write,
                addr,
                data,
                effect,
                ..
            } = event
            else {
                return None;
            };
            let port = match addr & !0x2000_0000 {
                0x4030 => PwmPort::Control,
                0x4032 => PwmPort::Cycle,
                0x4034 => PwmPort::Left,
                0x4036 => PwmPort::Right,
                0x4038 => PwmPort::Mono,
                _ => return None,
            };
            Some((effect, port, u16::try_from(data).unwrap()))
        })
        .collect();
    events.sort_by_key(|&(at, _, _)| at);
    events
}
