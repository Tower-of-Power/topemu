// SPDX-License-Identifier: MPL-2.0
//! The contract of `Ports::quiet_interrupt_distance`, which lets a
//! composition stop calling the chip at every dot.

use top_vdp::{
    Config, DotSink, Level4Ack, PalInterlace, PortRead, Ports, Raster, Region, VideoDot,
    VideoHackDefaults, VideoHacks,
};

/// Grants every DMA source beat at once and watches the Z80 INT points.
#[derive(Default)]
struct Bus {
    z80_int: bool,
    clocks: u16,
}

impl DotSink for Bus {
    fn ticked(&mut self, raster: &Raster, _: u64) {
        self.z80_int = raster.z80_vint_edge() || raster.z80_vint_end();
    }
    fn source(&mut self, _: u32, _: u64) -> Option<u16> {
        Some(0x1234)
    }
    fn dot(&mut self, _: u64, dot: &VideoDot) {
        self.clocks = dot.period / 3;
    }
}

/// What a composition reads from the chip without a port access.
fn observed(vdp: &Ports) -> (bool, bool, bool, u8) {
    (
        vdp.data_ready(true),
        vdp.data_ready(false),
        vdp.bus_request(),
        vdp.raster().ipl(),
    )
}

fn power_on(seed: u32) -> Ports {
    Ports::new(
        Config {
            region: Region::Ntsc,
            pal_interlace: PalInterlace::Fixed313,
            level4_ack: Level4Ack::Horizontal,
        },
        seed,
    )
}

/// One CPU access chosen by `r`: mode and interrupt registers, write and
/// read commands, the three DMA kinds, data words and acknowledges.
fn access(vdp: &mut Ports, r: u32) {
    const REGISTERS: [u16; 14] = [
        0x8114, 0x8134, 0x8154, 0x8174, 0x8004, 0x8014, 0x8a00, 0x8a03, 0x8c00, 0x8c81, 0x8c01,
        0x8f02, 0x8b00, 0x8b08,
    ];
    const DMA: [[u16; 7]; 3] = [
        [0x9306, 0x9400, 0x9500, 0x9600, 0x9700, 0x4000, 0x0080], // 68000 bus
        [0x9306, 0x9400, 0x9500, 0x9600, 0x9780, 0x4000, 0x0080], // fill
        [0x9306, 0x9400, 0x9500, 0x9600, 0x97c0, 0x4000, 0x00c0], // copy
    ];
    let pick = (r >> 9) as usize;
    match r % 512 {
        0..=95 => {
            vdp.write_control(REGISTERS[pick % REGISTERS.len()]);
        }
        96..=119 => {
            for word in [[0x4000, 0], [0x0000, 0], [0xc000, 0], [0x4000, 0x0010]][pick % 4] {
                vdp.write_control(word);
            }
        }
        // Rare: a fill or a copy holds the chip for a line or more.
        120 => {
            for word in DMA[pick % 3] {
                vdp.write_control(word);
            }
            // A fill waits for its data word.
            if pick % 3 == 1 && vdp.data_ready(true) {
                assert!(vdp.write_data(0x5a5a));
            }
        }
        121..=184 => vdp.acknowledge([2, 4, 6][pick % 3]),
        // A read strobe with a write command latched would lock the port.
        185..=216 => {
            if vdp.data_ready(false) {
                assert!(matches!(vdp.read_data(), PortRead::Word(_)));
            }
        }
        _ => {
            if vdp.data_ready(true) {
                assert!(vdp.write_data(r.to_be_bytes()[0].into()));
            }
        }
    }
}

#[test]
fn nothing_observable_moves_inside_the_quiet_distance() {
    let mut rng = 0x1234_5678_u32;
    let mut next = || {
        rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        rng >> 4
    };
    // Why the chip asked for the next dot: a DMA, a full FIFO, a pending
    // read-ahead. And what the dot at the distance did: IPL, Z80 INT.
    let (mut quiet_runs, mut dma, mut full, mut read_ahead) = (0_u32, 0_u32, 0_u32, 0_u32);
    let (mut ipl_moved, mut z80_point, mut busy_still) = (0_u32, 0_u32, 0_u32);
    for seed in 0..64 {
        let mut vdp = power_on(seed);
        vdp.write_control(0x8114);
        let mut at = 0_u64;
        let mut bus = Bus::default();
        let mut step = |vdp: &mut Ports, bus: &mut Bus| {
            let result = vdp.sample_dots(VideoHacks::DEFAULT, at, at + 1, bus);
            at += u64::from(bus.clocks.max(8)) * 3;
            result.is_ok()
        };
        for _ in 0..6_000 {
            // A CPU reaches the ports in bursts, with idle stretches between.
            if next() % 4 == 0 {
                for _ in 0..next() % 12 {
                    access(&mut vdp, next());
                }
            }
            if vdp.dma_phase() == top_vdp::DmaPhase::Unsupported {
                break;
            }
            let Some((distance, clocks)) = vdp.quiet_interrupt_distance() else {
                if vdp.dma_phase() != top_vdp::DmaPhase::Idle {
                    dma += 1;
                } else if !vdp.data_ready(true) {
                    full += 1;
                } else {
                    read_ahead += 1;
                }
                // The raster part of the rule holds whatever the chip does.
                let still = vdp.interrupt_distance().is_some_and(|(far, _)| far > 1);
                let ipl = vdp.raster().ipl();
                if !step(&mut vdp, &mut bus) {
                    break;
                }
                if still {
                    assert_eq!(vdp.raster().ipl(), ipl, "seed {seed}: IPL moved");
                    assert!(!bus.z80_int, "seed {seed}: a Z80 INT point");
                    busy_still += 1;
                }
                continue;
            };
            assert!(distance >= 1);
            quiet_runs += 1;
            let before = observed(&vdp);
            // The run may be cut by the next access, as a CPU would.
            let run = (distance - 1).min(u64::from(next() % 512));
            let mut ok = true;
            for dot in 0..run {
                ok = step(&mut vdp, &mut bus);
                if !ok {
                    break;
                }
                assert_eq!(
                    observed(&vdp),
                    before,
                    "seed {seed}: dot {} of {distance} moved an output",
                    dot + 1
                );
                assert!(!bus.z80_int, "seed {seed}: a Z80 INT point inside");
                assert!(u64::from(bus.clocks) >= clocks, "seed {seed}: short dot");
            }
            if !ok {
                break;
            }
            if run == distance - 1 {
                // The dot at the distance is the first that may move a line.
                assert!(step(&mut vdp, &mut bus));
                ipl_moved += u32::from(observed(&vdp).3 != before.3);
                z80_point += u32::from(bus.z80_int);
            }
        }
    }
    // The walk met every clause of the rule, not only an idle chip.
    let met = [
        quiet_runs, dma, full, read_ahead, ipl_moved, z80_point, busy_still,
    ];
    assert!(
        quiet_runs > 5_000 && met.iter().all(|&count| count > 50),
        "quiet runs, DMA, full FIFO, read-ahead, IPL moved, Z80 INT point, \
         still while busy: {met:?}"
    );
}

#[derive(Debug, PartialEq, Eq)]
enum Event {
    Error(top_vdp::RenderError),
    Tick(u64, top_vdp::Scalars),
    Source(u64, u32),
    Dot(u64, VideoDot),
}
#[derive(Default)]
struct Trace<const SPANS: bool>(Vec<Event>, u64, u32);
impl<const SPANS: bool> DotSink for Trace<SPANS> {
    const SPANS: bool = SPANS;
    fn ticked(&mut self, raster: &Raster, at: u64) {
        if !SPANS || raster.z80_vint_edge() || raster.z80_vint_end() {
            self.0.push(Event::Tick(at, raster.scalars()));
        }
    }
    fn source(&mut self, addr: u32, at: u64) -> Option<u16> {
        self.0.push(Event::Source(at, addr));
        Some(addr.to_le_bytes()[0].into())
    }
    fn dot(&mut self, at: u64, dot: &VideoDot) {
        self.2 |= dot.hack.bits();
        let mut sample = *dot;
        if SPANS {
            sample.hack = VideoHacks::STRICT;
        }
        self.0.push(Event::Dot(at, sample));
        self.1 = at + u64::from(dot.period);
    }
    fn span(
        &mut self,
        at: u64,
        line: u16,
        period: u16,
        hack: VideoHacks,
        count: usize,
        codes: &[top_bus::av::PixelCode],
    ) {
        assert_eq!(count, codes.len());
        self.2 |= hack.bits();
        for (i, &code) in codes.iter().enumerate() {
            self.dot(
                at + i as u64 * u64::from(period),
                &VideoDot {
                    code,
                    line,
                    period,
                    hack: VideoHacks::STRICT,
                },
            );
        }
    }
}

/// Single-dot calls always take the scalar renderer. Compare the entire sink
/// protocol (including the raster visible before service) at random CPU cuts.
#[test]
fn tile_runs_match_scalar_dots_across_port_traffic() {
    compare_port_traffic::<false>();
}

#[test]
fn span_runs_match_scalar_dots_across_port_traffic() {
    compare_port_traffic::<true>();
}

fn compare_port_traffic<const SPANS: bool>() {
    use top_state::Stateful;
    for seed in 0..24 {
        let config = Config {
            region: if seed & 1 == 0 {
                Region::Ntsc
            } else {
                Region::Pal
            },
            pal_interlace: PalInterlace::Fixed313,
            level4_ack: Level4Ack::Horizontal,
        };
        let mut pair = [Ports::new(config, seed), Ports::new(config, seed)];
        let mut traces = [Trace::<SPANS>::default(), Trace::<SPANS>::default()];
        let mut rng = seed + 1;
        for cut in 0..2200 {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let word = (rng >> 16) as u16;
            let end = traces[0].1 + u64::from(word & 4095) + 1;
            for (i, (p, trace)) in pair.iter_mut().zip(&mut traces).enumerate() {
                trace.0.clear();
                trace.2 = 0;
                if cut == 0 {
                    p.write_control(0x8154);
                    p.write_control(
                        0x8c00
                            | [0, 0x81][(seed as usize / 2) % 2]
                            | [0, 2, 6][(seed as usize / 4) % 3],
                    );
                }
                match rng % 16 {
                    0 => {
                        p.write_debug(word & 0x71c0).unwrap();
                    }
                    1 => {
                        p.write_debug(0).unwrap();
                    }
                    2..=4 => {
                        let reg = [2, 3, 4, 5, 7, 11, 13, 17, 18][usize::from(word) % 9];
                        p.write_control(0x8000 | (reg << 8) | (word & 255));
                    }
                    5 => {
                        p.write_control(0x8c00 | (word & 0x89) | [0, 2, 6][usize::from(word) % 3]);
                    }
                    6 => {
                        p.read_status(word, false);
                    }
                    _ => access(p, rng >> 4),
                }
                loop {
                    let until = if i == 0 { end } else { trace.1 + 1 };
                    let result = p.sample_dots(VideoHacks::DEFAULT, trace.1, until, trace);
                    if let Err(error) = result {
                        trace.0.push(Event::Error(error));
                        // Recover fast H32 at the same failing dot on both devices.
                        p.write_control(0x8c81);
                        break;
                    }
                    if trace.1 >= end {
                        break;
                    }
                }
            }
            if SPANS {
                // Pixel delivery occurs at span end. Compare native sample,
                // interrupt and source timestamps in their emulated order.
                for trace in &mut traces {
                    trace.0.sort_by_key(|event| match event {
                        Event::Tick(at, _) => (*at, 0),
                        Event::Source(at, _) => (*at, 1),
                        Event::Dot(at, _) => (*at, 2),
                        Event::Error(_) => (u64::MAX, 3),
                    });
                }
                assert_eq!(
                    traces[0].2, traces[1].2,
                    "hypotheses at seed {seed} cut {cut}"
                );
            }
            assert_eq!(traces[0].0, traces[1].0, "seed {seed} cut {cut}");
            assert_eq!(
                pair[0].scalars(),
                pair[1].scalars(),
                "seed {seed} cut {cut}"
            );
        }
        let memory = |p: &Ports| {
            let mut bytes = Vec::new();
            p.blocks(|block| bytes.extend_from_slice(block.bytes()));
            bytes
        };
        assert_eq!(memory(&pair[0]), memory(&pair[1]));
    }
}
