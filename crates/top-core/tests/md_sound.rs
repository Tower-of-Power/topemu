// SPDX-License-Identifier: MPL-2.0
//! M14-2. See firmware/md-sound/README.md for the pinned fixture build.
#[path = "../../top-music/src/driver/timing.rs"]
mod timing;

use std::{cell::RefCell, env, fs, num::NonZeroU64, path::PathBuf};
use timing::{
    DAC_DATA, DAC_FM, DAC_PSG, DAC_RESELECT, DAC_SLOT, FIRST_SLOT, FM_DATA, HALT_TAIL, MCLK_PER_T,
    PLAIN_FM, PLAIN_PSG, PLAIN_SLOT,
};

use sha2::{Digest, Sha256};
use top_bus::observe::{Detail, ObservationFact, SLOT_Z80_INT};
use top_core::{
    Apply, Board, CycleKind, Event, Flow, Inspect, Md, Observer, ProbeEvent, Rewind, RunOutcome,
    System, TableKind, Time,
};

#[derive(Default)]
struct Trace {
    irq: RefCell<Vec<u64>>,
    ports: RefCell<Vec<Strobe>>,
    start: Vec<u64>,
    done: Vec<u64>,
    dma: Vec<u64>,
    bus: Vec<u64>,
    reads: Vec<u64>,
}

impl Rewind for Trace {
    type Mark = [usize; 7];
    fn mark(&mut self) -> Self::Mark {
        [
            self.irq.get_mut().len(),
            self.ports.get_mut().len(),
            self.start.len(),
            self.done.len(),
            self.dma.len(),
            self.bus.len(),
            self.reads.len(),
        ]
    }
    fn rewind(&mut self, to: &Self::Mark) {
        self.irq.get_mut().truncate(to[0]);
        self.ports.get_mut().truncate(to[1]);
        self.start.truncate(to[2]);
        self.done.truncate(to[3]);
        self.dma.truncate(to[4]);
        self.bus.truncate(to[5]);
        self.reads.truncate(to[6]);
    }
}

fn mclk(edge: u64) -> u64 {
    assert_eq!(edge % 3, 0);
    edge / 3
}

impl Observer for Trace {
    type Reason = ();
    const ENABLED: bool = true;
    const MD_EVENTS: bool = true;
    const MD_BYTES: bool = false;

    fn md_fact(&self, fact: ObservationFact) {
        let at = mclk(fact.at.edge);
        match fact.context.detail {
            Detail::Interrupt { to: 1, .. } if fact.slot == SLOT_Z80_INT => {
                self.irq.borrow_mut().push(at);
            }
            Detail::Ym { port, byte } => self.ports.borrow_mut().push((at, port, byte)),
            Detail::Psg { byte, .. } => self.ports.borrow_mut().push((at, 4, byte)),
            _ => {}
        }
    }

    fn event(&mut self, master: u8, event: &Event) {
        if let Event::Cycle {
            addr, effect, kind, ..
        } = *event
        {
            let at = mclk(effect);
            match (master, kind, addr) {
                (1, CycleKind::Write, 0x1ff0) => self.start.push(at),
                (1, CycleKind::Write, 0x1ff1) => self.done.push(at),
                (1, CycleKind::Read, 0x8000..=0xffff) => self.reads.push(at),
                (0, CycleKind::Write, 0x00a1_1100) => self.bus.push(at),
                // Final DMA command beat, then the eight VDP source effects.
                (0, CycleKind::Write, 0x00c0_0006) | (2, CycleKind::Read, _) => self.dma.push(at),
                _ => {}
            }
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

#[test]
#[ignore = "requires pinned md-sound images"]
fn tone() {
    measure("tone");
}

#[test]
#[ignore = "requires pinned md-sound images"]
fn dense() {
    measure("dense");
}

#[test]
#[ignore = "requires pinned md-sound images"]
fn dac() {
    measure("dac");
}

#[test]
#[ignore = "requires pinned md-sound images"]
fn bank() {
    measure("bank");
}

#[test]
#[ignore = "requires pinned md-sound images"]
fn plain_bank() {
    measure("plain-bank");
}

fn measure(case: &str) {
    let dir = PathBuf::from(env::var_os("TOP_MD_SOUND_BUILD").unwrap());
    let manifest = include_str!("../../../firmware/md-sound/sha256");
    for region in ["ntsc", "pal"] {
        for load in [0, 1] {
            let name = &format!("{case}-{region}-{load}.bin");
            let digest = manifest
                .lines()
                .filter_map(|s| s.split_once("  "))
                .find(|(_, file)| file == name)
                .unwrap()
                .0;
            let rom = fs::read(dir.join(name)).unwrap();
            assert_eq!(format!("{:x}", Sha256::digest(&rom)), digest);
            let sum = rom[512..].chunks_exact(2).fold(0_u16, |sum, w| {
                sum.wrapping_add(u16::from_be_bytes([w[0], w[1]]))
            });
            assert_eq!(sum.to_be_bytes(), rom[0x18e..0x190]);
            let pal = region == "pal";
            let board = Board {
                pal,
                tmss: pal,
                version: u8::from(pal),
                ..Board::EARLY_NTSC
            };
            let frame = 3420 * if pal { 313 } else { 262 };
            let mut md =
                System::<Md>::power_on(board, rom.as_slice().into(), Box::new([]), NonZeroU64::MIN)
                    .unwrap();
            let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
            let cut = Time::md(5 * frame * 3);
            assert_eq!(
                md.run_until(&mut trace, cut, &mut md.slot()),
                RunOutcome::Reached(cut)
            );
            report(name, &rom, &trace.obs, frame, pal);
        }
    }
}

fn report(name: &str, rom: &[u8], trace: &Trace, frame: u64, pal: bool) {
    let ports = trace.ports.borrow();
    let irq = trace.irq.borrow();
    let verbose = env::var_os("TOP_MD_SOUND_TRACE").is_some();
    let dac = name.starts_with("dac") || name.starts_with("bank");
    let loaded = name.ends_with("-1.bin");
    let hz: u64 = if pal { 53_203_424 } else { 53_693_175 };
    let plain_bank = name.starts_with("plain-bank");
    let offset = match name.split('-').next() {
        Some("plain") => 0xff06,
        Some("bank") => 0xfeff,
        _ => 0x8000,
    };
    let mut stream = &rom[offset..];
    let mut last_sample = None;
    let capacity = match (dac, pal) {
        (true, false) => 189,
        (true, true) => 226,
        (false, false) => 492,
        (false, true) => 588,
    };
    assert_eq!(irq.len(), 5);
    assert_eq!(trace.start.len(), 5);
    assert_eq!(trace.done.len(), 4);
    let setup: Vec<_> = ports
        .iter()
        .take_while(|p| p.0 < trace.start[0])
        .map(|&(_, p, b)| (p, b))
        .collect();
    let expected_setup: &[_] = if dac { &[(0, 0x2a)] } else { &[] };
    assert_eq!(setup, expected_setup);
    let mut worst = (0, 0, u64::MAX, 0, 0, 0, 0);
    for tick in 0..4 {
        let start = trace.start[tick];
        let latency = start - irq[tick];
        assert_eq!(irq[tick + 1] - irq[tick], frame);
        assert!((410..=455).contains(&latency));
        let halt = trace.done[tick] + 8 * MCLK_PER_T;
        assert!(halt < irq[tick + 1], "{name} missed VBlank");
        let margin = irq[tick + 1] - halt;
        assert!(
            halt > irq[tick] + 177 * MCLK_PER_T,
            "{name} retired HALT inside INT pulse"
        );
        let window = start..trace.start[tick + 1];
        let reads = trace.reads.iter().filter(|at| window.contains(at)).count();
        let initial = stream.len();
        let (count, expected) = schedule(&mut stream, dac);
        assert_eq!(reads, initial - stream.len());
        let bytes_min = (reads as u64 * hz * 60) / frame;
        let actual: Vec<_> = ports
            .iter()
            .copied()
            .filter(|p| window.contains(&p.0))
            .collect();
        assert_eq!(actual.len(), expected.len());
        let epoch = trace.start[0] + frame * tick as u64;
        let (jitter, sample_gap) =
            check_writes(&actual, &expected, epoch, &mut last_sample, dac, verbose);
        let spacing = gaps(&actual);
        let host = trace.load(window, irq[tick], loaded);
        let slot_t = if dac { DAC_SLOT } else { PLAIN_SLOT };
        let switch_t = if plain_bank && tick == 0 { 136 } else { 0 };
        let stall =
            halt - start - (FIRST_SLOT + count * slot_t + switch_t + HALT_TAIL) * MCLK_PER_T;
        println!(
            "{name} tick={tick} slots={count}/{capacity} writes={} bytes={reads} bytes/min={bytes_min} latency={latency} margin={margin} spacing={spacing:?} gap={sample_gap} jitter={jitter} host={host:?} stall={stall}",
            actual.len()
        );
        worst = (
            worst.0.max(jitter),
            worst.1.max(sample_gap),
            worst.2.min(margin),
            worst.3.max(host[1] - host[0]),
            worst.4.max(host[3] - host[2]),
            worst.5.max(host[3]),
            worst.6.max(stall),
        );
        let slots = match (name.split('-').next(), tick) {
            (Some("tone"), 0) => 1,
            (Some("tone"), _) => 3,
            (Some("plain"), _) => 83,
            _ => capacity,
        };
        assert_eq!(count, slots);
        if !loaded {
            assert_eq!(stall, 0);
        }
        if dac {
            assert_eq!(spacing, [Some(405), Some(1440), Some(4725)]);
        } else if name.starts_with("dense") {
            assert_eq!(spacing, [Some(405), Some(1410), None]);
        }
    }
    assert_eq!(&stream[..2], &[0, 0]);
    if loaded {
        assert!(worst.6 > 0, "{name} had no loaded ticks with a stall");
    }
    assert_eq!(worst, golden(name), "{name}");
}

// Error, DAC gap, nominal HALT margin, DMA span, BUSREQ span,
// latest BUSREQ release relative to INT, and stall, all in MCLK.
fn golden(name: &str) -> (u64, u64, u64, u64, u64, u64, u64) {
    match name {
        "bank-ntsc-0.bin" | "dac-ntsc-0.bin" => (30, 7770, 1360, 0, 0, 0, 0),
        "bank-ntsc-1.bin" | "dac-ntsc-1.bin" => (405, 7530, 955, 378, 252, 3076, 405),
        "bank-pal-0.bin" | "dac-pal-0.bin" => (30, 7350, 940, 0, 0, 0, 0),
        "bank-pal-1.bin" | "dac-pal-1.bin" => (405, 7170, 550, 378, 252, 3059, 405),
        "dense-ntsc-0.bin" => (30, 0, 1390, 0, 0, 0, 0),
        "dense-ntsc-1.bin" => (630, 0, 790, 378, 252, 3146, 615),
        "dense-pal-0.bin" => (30, 0, 1570, 0, 0, 0, 0),
        "dense-pal-1.bin" => (585, 0, 1000, 378, 252, 3115, 570),
        "plain-bank-ntsc-0.bin" => (30, 0, 741_715, 0, 0, 0, 0),
        "plain-bank-ntsc-1.bin" => (630, 0, 741_295, 378, 252, 3146, 630),
        "plain-bank-pal-0.bin" => (30, 0, 916_120, 0, 0, 0, 0),
        "plain-bank-pal-1.bin" => (585, 0, 915_715, 378, 252, 3115, 600),
        "tone-ntsc-0.bin" => (30, 0, 888_925, 0, 0, 0, 0),
        "tone-ntsc-1.bin" => (735, 0, 888_220, 378, 462, 3286, 735),
        "tone-pal-0.bin" => (30, 0, 1_063_360, 0, 0, 0, 0),
        "tone-pal-1.bin" => (450, 0, 1_062_910, 378, 252, 3115, 465),
        _ => panic!("unprofiled fixture {name}"),
    }
}

impl Trace {
    fn load(&self, window: std::ops::Range<u64>, irq: u64, loaded: bool) -> [u64; 4] {
        let in_tick = |times: &[u64]| {
            times
                .iter()
                .copied()
                .filter(|at| window.contains(at))
                .collect::<Vec<_>>()
        };
        let dma = in_tick(&self.dma);
        let bus = in_tick(&self.bus);
        if !loaded {
            assert!(dma.is_empty() && bus.is_empty());
            return [0; 4];
        }
        assert_eq!(dma.len(), 9);
        assert_eq!(bus.len(), 2);
        assert!(dma[8] <= bus[0]);
        // Command to last source word, then BUSREQ assertion to release.
        [dma[0] - irq, dma[8] - irq, bus[0] - irq, bus[1] - irq]
    }
}

fn check_writes(
    actual: &[Strobe],
    expected: &[Strobe],
    epoch: u64,
    last_sample: &mut Option<u64>,
    dac: bool,
    verbose: bool,
) -> (u64, u64) {
    let mut jitter = 0;
    let mut sample_gap = 0;
    // The setup writes select $2A. Track the physical latch across FM
    // service, including part II writes and the restore to part I.
    let mut selected = (0, 0x2a);
    for (index, (&(at, port, byte), &(offset, p, b))) in actual.iter().zip(expected).enumerate() {
        assert_eq!((port, byte), (p, b), "strobe {index}");
        let delta = at.abs_diff(epoch + offset);
        if verbose {
            println!(
                "write={index} port={port} value={byte:02x} mclk={at} scheduled={} abs_jitter={delta}",
                epoch + offset
            );
        }
        jitter = jitter.max(delta);
        if port == 0 || port == 2 {
            selected = (port, byte);
        } else if dac
            && port == 1
            && selected == (0, 0x2a)
            && let Some(last) = last_sample.replace(at)
        {
            sample_gap = sample_gap.max(at - last);
        }
    }
    if dac {
        assert_eq!(selected, (0, 0x2a));
    }
    (jitter, sample_gap)
}

// Independent expansion of one ROM record. Times are nominal offsets in
// MCLK from the marker. 15 MCLK/T, 60 T setup, no external holds.
type Strobe = (u64, u8, u8);
const PSG: u8 = 4;

fn schedule(stream: &mut &[u8], dac: bool) -> (u64, Vec<Strobe>) {
    let count = u64::from(u16::from_le_bytes(stream[..2].try_into().unwrap()));
    *stream = &stream[2..];
    let mut take = || {
        let value = stream[0];
        *stream = &stream[1..];
        value
    };
    let mut writes = Vec::new();
    for slot in 0..count {
        let at = FIRST_SLOT + slot * if dac { DAC_SLOT } else { PLAIN_SLOT };
        if dac {
            writes.push(((at + DAC_DATA) * MCLK_PER_T, 1, take()));
        }
        match take() {
            port @ (0 | 2) => {
                let fm = at + if dac { DAC_FM } else { PLAIN_FM };
                writes.push((fm * MCLK_PER_T, port, take()));
                writes.push(((fm + FM_DATA) * MCLK_PER_T, port + 1, take()));
                if dac {
                    writes.push(((at + DAC_RESELECT) * MCLK_PER_T, 0, 0x2a));
                }
            }
            // The PSG bridge effect precedes retirement by 3 T (md/effects.rs).
            PSG => writes.push((
                (at + if dac { DAC_PSG } else { PLAIN_PSG }) * MCLK_PER_T,
                PSG,
                take(),
            )),
            5 => assert_eq!(take(), 2),
            6 => {}
            op => panic!("unexpected slot {op}"),
        }
    }
    (count, writes)
}

fn gaps(ports: &[Strobe]) -> [Option<u64>; 3] {
    let mut min = [None; 3];
    let mut prev = None;
    for &(at, port, _) in ports {
        if port == PSG {
            continue;
        }
        let data = port & 1;
        if let Some((last, kind)) = prev {
            let index = match (kind, data) {
                (0, 1) => 0,
                (1, 0) => 1,
                (1, 1) => 2,
                _ => panic!("unexpected YM address"),
            };
            let gap = at - last;
            min[index] = Some(min[index].unwrap_or(u64::MAX).min(gap));
        }
        prev = Some((at, data));
    }
    min
}
