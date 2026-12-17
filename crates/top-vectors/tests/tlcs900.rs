// SPDX-License-Identifier: MPL-2.0
//! ADR-0019 CPU2 oracle scope. MAME observations are single-source.
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU64,
    path::Path,
};
use top_state::{
    Form, MachineIdentity, MemBlock, Pod, Scratch, StateError, Stateful, Synced, decode, encode,
    size_bound,
};
use top_tlcs900::{
    Bus, Cpu, Data, Descriptor, Grant, Kind, Offer, Registers, Request, Scalars, Stop,
};

#[derive(Deserialize)]
struct Bank {
    xwa: u32,
    xbc: u32,
    xde: u32,
    xhl: u32,
}
#[derive(Deserialize)]
struct Channel {
    source: u32,
    destination: u32,
    count: u16,
    mode: u8,
}
#[derive(Deserialize)]
struct Snapshot {
    pc: u32,
    sr: u16,
    f_alt: u8,
    bank: u8,
    banks: [Bank; 4],
    xix: u32,
    xiy: u32,
    xiz: u32,
    xssp: u32,
    #[serde(rename = "xnsp")]
    _xnsp: u32,
    dma: [Channel; 4],
}
impl Snapshot {
    fn regs(self) -> Registers {
        assert!(self.pc < 1 << 24 && self.bank < 4);
        assert_eq!((self.sr >> 8) & 3, u16::from(self.bank));
        Registers {
            pc: self.pc,
            sr: self.sr,
            f_alt: self.f_alt,
            banks: self.banks.map(|b| [b.xwa, b.xbc, b.xde, b.xhl]),
            index: [self.xix, self.xiy, self.xiz, self.xssp],
            dma: self.dma.map(|c| top_tlcs900::Dma {
                source: c.source,
                destination: c.destination,
                count: c.count,
                mode: c.mode,
            }),
            intnest: Registers::COLD.intnest,
        }
    }
}
#[derive(Deserialize)]
struct Block {
    address: u32,
    bytes: String,
}
fn bytes(s: &str) -> Vec<u8> {
    assert!(
        !s.is_empty()
            && s.len() % 2 == 0
            && s.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}
fn memory(blocks: &[Block]) -> BTreeMap<u32, u8> {
    let mut map = BTreeMap::new();
    let mut end = 0;
    for b in blocks {
        assert!(b.address >= end);
        end = b.address;
        for value in bytes(&b.bytes) {
            assert!(end < 1 << 24 && map.len() < 32);
            map.insert(end, value);
            end += 1;
        }
    }
    map
}
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Access {
    address: u32,
    kind: String,
    value: u8,
}
#[derive(Debug, PartialEq, Eq)]
enum Event {
    Start(Request),
    Finish(u64, Data),
    Byte(Access),
    Stream(Access),
    Ack(Offer, u64),
    Stop(Stop, u64, Offer, bool),
    Sample(u64),
    Poll(u64),
}
#[derive(Clone, Copy, Pod, Debug, PartialEq, Eq)]
struct Ram {
    #[id(1)]
    address: [u32; 32],
    #[id(2)]
    data: [u8; 32],
    #[id(3)]
    len: u8,
    #[id(4)]
    phase: u8,
    #[id(5)]
    req: Request,
    #[id(6)]
    mame: bool,
    #[id(7)]
    offer: Offer,
    #[id(8)]
    asserted: u64,
    #[id(9)]
    gear_write: bool,
    #[id(10)]
    withdrawn: bool,
}
impl Ram {
    pub const EMPTY: Self = Self {
        address: [0; 32],
        data: [0; 32],
        len: 0,
        phase: 0,
        req: Request::IDLE,
        mame: false,
        offer: Offer::NONE,
        asserted: 0,
        gear_write: false,
        withdrawn: false,
    };
}

impl Ram {
    fn read(&self, address: u32) -> Option<u8> {
        self.address[..usize::from(self.len)]
            .iter()
            .position(|a| *a == address)
            .map(|i| self.data[i])
    }
    fn write(&mut self, address: u32, value: u8) {
        let len = usize::from(self.len);
        let i = self.address[..len]
            .iter()
            .position(|a| *a == address)
            .unwrap_or_else(|| {
                self.address[len] = address;
                self.len += 1;
                len
            });
        self.data[i] = value;
    }
}
struct Port<'a> {
    ram: &'a mut Ram,
    events: &'a mut Vec<Event>,
}
impl Bus for Port<'_> {
    fn descriptor(&self, address: u32) -> Descriptor {
        if self.ram.gear_write && address == 0x80 {
            return Descriptor::external(false, 2);
        }
        Descriptor {
            wide: !self.ram.mame,
            ..Descriptor::NARROW
        }
    }
    fn start(&mut self, r: Request, _: u64) -> Grant {
        // Save posted requests and the grant on the bus side too. Splitting
        // between retries must never duplicate a strobe or change its ID.
        if self.ram.phase == 0 {
            self.ram.req = r;
            self.ram.phase = 1;
            self.events.push(Event::Start(r));
            return Grant::Posted;
        }
        if r.descriptor.external && self.ram.phase == 1 {
            self.ram.phase = 5;
            return Grant::Open;
        }
        assert_eq!(self.ram.phase, if r.descriptor.external { 5 } else { 1 });
        assert_eq!(self.ram.req, r);
        self.ram.phase = 2;
        Grant::Granted {
            end: r.end() + if r.descriptor.external { 19 * 4 } else { 0 },
        }
    }
    fn finish(&mut self, r: Request, end: u64, limit: u64) -> Option<Data> {
        assert!(end < limit);
        assert_eq!(self.ram.req, r);
        assert!((2..=4).contains(&self.ram.phase));
        if self.ram.phase < 4 {
            self.ram.phase += 1;
            return None;
        }
        self.ram.phase = 0;
        let mut data = Data::default();
        for n in 0..r.bytes {
            let address = (r.address + u32::from(n)) & 0xff_ffff;
            let value = if r.write {
                let b = r.value.to_le_bytes()[usize::from(n)];
                self.ram.write(address, b);
                b
            } else if let Some(b) = self.ram.read(address) {
                b
            } else {
                panic!("unspecified {r:?}");
            };
            data.value |= u16::from(value) << (8 * n);
            let tap = Access {
                address,
                kind: if r.write { "write" } else { "read" }.into(),
                value,
            };
            self.events
                .push(if matches!(r.kind, Kind::Refill | Kind::Demand) {
                    Event::Stream(tap)
                } else {
                    Event::Byte(tap)
                });
        }
        self.events.push(Event::Finish(end, data));
        Some(data)
    }
    fn sample(&mut self, edge: u64) -> Offer {
        self.events.push(Event::Sample(edge));
        if edge > self.ram.asserted {
            self.ram.offer
        } else {
            Offer::NONE
        }
    }
    fn acknowledge(&mut self, selected: Offer, tick: u64) -> u8 {
        assert_eq!(selected, self.ram.offer);
        self.events.push(Event::Ack(selected, tick));
        self.ram.offer = Offer::NONE;
        if self.ram.withdrawn {
            0x28
        } else {
            selected.vector
        }
    }
}

#[derive(Copy, Clone, Pod, PartialEq, Eq, Debug)]
struct Image {
    #[id(1)]
    cpu: Scalars,
    #[id(2)]
    ram: Ram,
}
impl Image {
    pub const COLD: Self = Self {
        cpu: Scalars::COLD,
        ram: Ram::EMPTY,
    };
}

struct Rig {
    cpu: Cpu,
    ram: Ram,
}
impl Stateful for Rig {
    type Scalars = Image;
    type Config = ();
    const CHUNK: [u8; 4] = *b"RIG9";
    const VERSION: u16 = 2;
    fn config(&self) -> &() {
        &()
    }
    fn save_scalars(&self, s: &mut Image) {
        self.cpu.save_scalars(&mut s.cpu);
        s.ram = self.ram;
    }
    fn load_scalars(&mut self, s: &Image) {
        self.cpu.load_scalars(&s.cpu);
        self.ram = s.ram;
    }
    fn validate(s: &Image, (): &()) -> Result<(), StateError> {
        if s.ram.len > 32 || s.ram.phase > 5 {
            return Err(StateError::InvalidScalar);
        }
        Cpu::validate(&s.cpu, &())
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}
fn fresh(rig: Rig, id: u64) -> Synced<Rig> {
    Synced::new(
        rig,
        NonZeroU64::new(id).unwrap(),
        &MachineIdentity {
            fingerprint: *b"tlcs900h-seed-v1",
            behaviour_epoch: 2,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        },
    )
    .unwrap()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Straight,
    Split,
    Random,
}
fn run(regs: Registers, ram: Ram, mode: Mode) -> (Image, Vec<Event>, Registers) {
    let mut cpu = Cpu::new(regs);
    cpu.set_gear(0);
    play(&cpu, ram, mode, &[Stop::Retired])
}
fn play(cpu: &Cpu, ram: Ram, mode: Mode, stops: &[Stop]) -> (Image, Vec<Event>, Registers) {
    let mut m = fresh(Rig { cpu: *cpu, ram }, 1);
    let mut stop_index = 0;
    let mut scratch = Scratch::new(Image::COLD);
    let mut wire = vec![0; size_bound(&m)];
    let mut events = vec![];
    let mut bound = if mode == Mode::Straight { 4097 } else { 0 };
    let mut seed = 0x9e37_79b9u32;
    for id in 2..20000 {
        let rig = &mut m.sys;
        let mut port = Port {
            ram: &mut rig.ram,
            events: &mut events,
        };
        let stop = rig.cpu.advance(&mut port, bound);
        if rig.ram.gear_write && rig.ram.read(0x80) == Some(4) {
            rig.cpu.set_gear(4);
            rig.ram.gear_write = false;
        }
        match stop {
            Stop::Retired | Stop::Element | Stop::Standby | Stop::Boundary | Stop::Entry => {
                assert_eq!(stops[stop_index], stop);
                stop_index += 1;
                events.push(Event::Stop(
                    stop,
                    rig.cpu.time(),
                    rig.cpu.accepted(),
                    rig.cpu.halted(),
                ));
                if stop != Stop::Entry {
                    events.push(Event::Poll(rig.cpu.poll().0));
                }
                if stop_index == stops.len() {
                    let mut image = Image::COLD;
                    rig.save_scalars(&mut image);
                    return (image, events, *rig.cpu.registers());
                }
            }
            Stop::Bound => {
                assert!(bound < 4097, "seed budget exceeded");
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                bound = (bound
                    + if mode == Mode::Random {
                        1 + u64::from(seed >> 29)
                    } else {
                        1
                    })
                .min(4097);
            }
            Stop::Progress | Stop::Pending => {}
            _ => panic!("unexpected {stop:?}"),
        }
        if mode == Mode::Split {
            let key = m.sys.cpu.continuation();
            m.set_cut(top_time::Time::md(m.sys.cpu.time()));
            encode(&m, Form::Positional, &mut wire, &mut scratch).unwrap();
            let mut next = fresh(
                Rig {
                    cpu: Cpu::default(),
                    ram: Ram::EMPTY,
                },
                id,
            );
            decode(&mut next, Form::Positional, &wire, &mut scratch).unwrap();
            assert_eq!(next.sys.cpu.continuation(), key);
            m = next;
        }
    }
    panic!("no retirement")
}
fn difference(a: &[Event], b: &[Event]) -> Option<usize> {
    a.iter()
        .zip(b)
        .position(|(a, b)| a != b)
        .or_else(|| (a.len() != b.len()).then_some(a.len().min(b.len())))
}
#[test]
fn detects_reordering_and_duplicate_poll() {
    let mut ram = Ram {
        mame: true,
        ..Ram::EMPTY
    };
    ram.write(1, 0);
    ram.write(0, 0x28); // PUSH WA on a byte-wide bus gives two distinct strobes.
    let (_, baseline, _) = run(Registers::COLD, ram, Mode::Straight);
    let (_, mut events, _) = run(Registers::COLD, ram, Mode::Split);
    assert_eq!(difference(&baseline, &events), None);

    let mut strobes = events
        .iter()
        .enumerate()
        .filter_map(|(n, e)| matches!(e, Event::Byte(_)).then_some(n));
    let first = strobes.next().unwrap();
    let second = strobes.next().unwrap();
    events.swap(first, second);
    assert_eq!(difference(&baseline, &events), Some(first));
    events.swap(first, second);

    let Some(&Event::Poll(edge)) = events.last() else {
        panic!("missing retirement poll");
    };
    events.push(Event::Poll(edge));
    assert_eq!(difference(&baseline, &events), Some(baseline.len()));
}
#[allow(clippy::too_many_lines)]
fn check_vector(v: &Value, mame: bool, id: &str) {
    let initial: Snapshot = serde_json::from_value(v["initial"].clone()).unwrap();
    let mut expected: Snapshot = serde_json::from_value(v["final"].clone()).unwrap();
    let bank = expected.bank;
    let regs = initial.regs();
    let code = bytes(v["instruction"].as_str().unwrap());
    assert_eq!(top_tlcs900::decode(&code).unwrap().1, code.len());
    assert!(v.get("reference").is_none_or(Value::is_string));
    let mut ram = Ram { mame, ..Ram::EMPTY };
    for (a, b) in
        memory(&serde_json::from_value::<Vec<Block>>(v["memory_initial"].clone()).unwrap())
    {
        ram.write(a, b);
    }
    for (n, b) in code.into_iter().enumerate() {
        assert_eq!(ram.read(regs.pc + u32::try_from(n).unwrap()), Some(b));
    }
    // T9-002 pins the exact raw discrepancy rather than masking SR.
    if mame
        && matches!(
            id,
            "decf-00"
                | "decf-04"
                | "decf-08"
                | "decf-12"
                | "incf-03"
                | "incf-07"
                | "incf-11"
                | "incf-15"
        )
    {
        assert_eq!(expected.sr & 0x400, 0x400);
        expected.sr ^= 0x400;
    }
    let expected = expected.regs();
    assert_eq!(regs.sr & 0x8c00, 0x8800);
    assert_eq!(expected.sr & 0x8c00, 0x8800);
    let final_mem =
        memory(&serde_json::from_value::<Vec<Block>>(v["memory_final"].clone()).unwrap());
    let mut baseline: Option<(Image, Vec<Event>)> = None;
    for mode in [Mode::Straight, Mode::Split, Mode::Random] {
        let (image, events, result) = run(regs, ram, mode);
        assert_eq!(result.bank(), bank, "{id}");
        // INTNEST is absent from the ADR-0019 vector row. Keep comparing
        // it in the full CPU images across modes below.
        let expected = Registers {
            intnest: result.intnest,
            ..expected
        };
        assert_eq!(result, expected, "{id} {mode:?} {:?}", v.get("reference"));
        for n in 0..usize::from(image.ram.len) {
            let address = image.ram.address[n];
            if ram.read(address) != image.ram.read(address) {
                assert!(
                    final_mem.contains_key(&address),
                    "{id} unlisted write at {address:x}"
                );
            }
        }
        for (&a, &b) in &final_mem {
            assert_eq!(image.ram.read(a), Some(b), "{id} {a:x}");
        }
        let data: Vec<_> = events
            .iter()
            .filter_map(|e| {
                if let Event::Byte(a) = e {
                    Some(a.clone())
                } else {
                    None
                }
            })
            .collect();
        if !v.get("data_accesses").unwrap().is_null() {
            let distinct: Vec<_> = data
                .iter()
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            assert_eq!(
                distinct,
                serde_json::from_value::<Vec<Access>>(v["data_accesses"].clone()).unwrap(),
                "{id}"
            );
        }
        check_bus(v, id, &ram, &events, &data, result.pc);
        if let Some((prior, log)) = &baseline {
            assert_eq!(difference(log, &events), None, "{id} {mode:?}");
            assert_eq!(&image, prior, "{id} {mode:?}");
        } else {
            baseline = Some((image, events));
        }
    }
}
#[test]
fn pinned_seeds() {
    let Some(root) = std::env::var_os("TOP_CORPUS_DIR") else {
        eprintln!("skipped TLCS seeds: TOP_CORPUS_DIR unset");
        return;
    };
    for row in include_str!("../../../corpus/oracles/tlcs900h.sha256").lines() {
        let (hash, file) = row.split_once("  ").unwrap();
        let raw =
            std::fs::read_to_string(Path::new(&root).join("oracles/tlcs900h").join(file)).unwrap();
        assert_eq!(format!("{:x}", Sha256::digest(raw.as_bytes())), hash);
        let mut lines = raw
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap());
        let h = lines.next().unwrap();
        let mame = file == "mame-ngpc-v1.jsonl";
        assert_eq!(h["format"], "tlcs900h-single-step");
        assert_eq!(h["version"], 1);
        assert_eq!(h["suite"], file.trim_end_matches(".jsonl"));
        assert_eq!(h["entry"], "cold");
        assert_eq!(h["boundary"], "one-instruction");
        assert!(h.get("bus_clock").unwrap().is_null());
        let p = &h["provenance"];
        for name in ["producer", "revision", "confidence"] {
            assert!(!p[name].as_str().unwrap().is_empty());
        }
        assert!(
            p["options"].is_object() && !p["generation_command"].as_array().unwrap().is_empty()
        );
        assert!(
            p["generation_command"]
                .as_array()
                .unwrap()
                .iter()
                .all(Value::is_string)
        );
        if mame {
            assert_eq!(p["confidence"], "single-source (MAME)");
            assert_eq!(p["binary_sha256"].as_str().unwrap().len(), 64);
            assert_eq!(p["options"]["bios_sha1"].as_str().unwrap().len(), 40);
        } else {
            assert_eq!(p["confidence"], "official");
        }
        let mut ids = BTreeSet::new();
        for v in lines {
            let id = v["id"].as_str().unwrap();
            assert!(ids.insert(id.to_string()));
            check_vector(&v, mame, id);
        }
        assert_eq!(ids.len(), if mame { 256 } else { 6 });
        println!(
            "{file}: {} passed in each of straight, every stop, random",
            ids.len()
        );
    }
}

// Hand-expanded cold seed rows, CPU §§7–8. Each pair is the number of
// sequential stream bytes and the elapsed local states, including demand.
// T9-003 pins the producer's different lookahead separately.
fn check_bus(v: &Value, id: &str, ram: &Ram, events: &[Event], data: &[Access], next: u32) {
    let pc = 0x4100;
    let taken = next == pc + 8;
    let (sequential, states) = match (ram.mame, id.rsplit_once('-').unwrap().0) {
        (true, "nop" | "rcf" | "ex-f-alt" | "incf" | "decf" | "add-a-a" | "ldf" | "ld-a-imm") => {
            (2, 4)
        }
        (true, "ld-wa-imm") => (3, 6),
        (true, "ld-xbc-imm") => (5, 10),
        (true, "push-a") => (1, 5),
        (true, "push-sr") => (1, 7),
        (true, "pop-a") => (2, 6),
        (true, "pop-sr" | "inc-xix-mem") => (2, 8),
        (true, "jr-z") => (2, if taken { 7 } else { 4 }),
        (false, "nop" | "ld-a-imm") => (4, 4),
        (false, "push-a") => (2, 5),
        (false, "pop-a") => (4, 6),
        (false, "jr-z") => (4, if taken { 7 } else { 4 }),
        _ => panic!("unclassified seed {id}"),
    };
    let stream = |address| Access {
        address,
        kind: "read".into(),
        value: ram.read(address).unwrap(),
    };
    let mut expected: Vec<_> = (pc..pc + sequential).map(stream).collect();
    if taken {
        expected.push(stream(next));
        if !ram.mame {
            expected.push(stream(next + 1));
        }
    }
    let stream_len = expected.len();
    expected.extend_from_slice(data);
    let actual: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            Event::Byte(a) => Some((false, a)),
            Event::Stream(a) => Some((true, a)),
            _ => None,
        })
        .collect();
    assert_eq!(
        actual,
        expected
            .iter()
            .enumerate()
            .map(|(i, a)| (i < stream_len, a))
            .collect::<Vec<_>>(),
        "{id}"
    );
    assert!(
        events.contains(&Event::Stop(Stop::Retired, states * 4, Offer::NONE, false)),
        "{id}"
    );
    let mut samples = vec![];
    if ram.mame && (taken || id.starts_with("inc-xix-mem-")) {
        // A byte-wide second demand may turn out to be terminal.
        samples.push(12);
    }
    samples.push(states * 4 - 4);
    assert_eq!(
        events
            .iter()
            .filter_map(|e| if let Event::Sample(t) = e {
                Some(*t)
            } else {
                None
            })
            .collect::<Vec<_>>(),
        samples,
        "{id}"
    );
    assert_eq!(events.last(), Some(&Event::Poll(states * 4 - 4)), "{id}");
    if !ram.mame {
        assert!(v.get("bus_events").unwrap().is_null());
        return;
    }
    let taps = v["bus_events"].as_array().unwrap();
    let lookahead = v["instruction"].as_str().unwrap().len() / 2 + 3;
    assert_eq!(taps.len(), lookahead + data.len(), "{id}");
    for (i, e) in taps.iter().enumerate() {
        assert!(e.get("cycle").unwrap().is_null());
        let a: Access = serde_json::from_value(e.clone()).unwrap();
        if i < lookahead {
            assert_eq!(e["region"], "instruction-stream");
            let expected = if i < sequential as usize {
                actual[i].1.clone()
            } else {
                stream(pc + u32::try_from(i).unwrap())
            };
            assert_eq!(a, expected, "{id} tap {i}");
        } else {
            assert_eq!(e["region"], "data");
            assert_eq!(a, data[i - lookahead], "{id} tap {i}");
        }
    }
}

fn script(cpu: &Cpu, ram: Ram, stops: &[Stop]) -> (Image, Vec<Event>, Registers) {
    let baseline = play(cpu, ram, Mode::Straight, stops);
    for mode in [Mode::Split, Mode::Random] {
        let result = play(cpu, ram, mode, stops);
        assert_eq!(difference(&baseline.1, &result.1), None, "{mode:?}");
        assert_eq!(baseline.0, result.0);
    }
    baseline
}

#[test]
fn gear_wait_halt_and_irq() {
    // ADR-0019: a waited gear strobe at tick 100, off the cold grid.
    // The sample at a rise sees only changes strictly before that tick.
    for asserted in [611, 612, 613] {
        let offer = Offer {
            level: 7,
            vector: 0x20,
            id: 13,
            dma: false,
        };
        let mut ram = Ram {
            gear_write: true,
            offer,
            asserted,
            ..Ram::EMPTY
        };
        for a in 4..10 {
            ram.write(a, 0);
        }
        for n in 0..4 {
            ram.write(0xff_ff20 + n, 0);
        }
        ram.write(0, 0);
        ram.write(1, 0);
        let mut cpu = Cpu::queued(Registers::COLD, &[8, 0x80, 4, 5]).unwrap();
        cpu.set_gear(0);
        let mut stops = vec![Stop::Retired, Stop::Retired, Stop::Standby];
        if asserted >= 612 {
            stops.push(Stop::Standby);
        }
        stops.push(Stop::Entry);
        let (image, events, regs) = script(&cpu, ram, &stops);
        let wake = if asserted < 612 { 612 } else { 740 };
        assert!(events.contains(&Event::Stop(Stop::Retired, 100, Offer::NONE, false)));
        assert!(events.contains(&Event::Stop(Stop::Retired, 484, Offer::NONE, true)));
        assert!(events.contains(&Event::Stop(Stop::Standby, wake, offer, false)));
        let samples: Vec<_> = events
            .iter()
            .filter_map(|e| {
                if let Event::Sample(t) = e {
                    Some(*t)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(
            samples,
            if asserted < 612 {
                vec![96, 420, 612]
            } else {
                vec![96, 420, 612, 740]
            }
        );
        assert_eq!(image.ram.read(0xfc), Some(4));
        assert_eq!((regs.pc, regs.intnest), (0, 1));
        assert_eq!(
            events.last(),
            Some(&Event::Stop(
                Stop::Entry,
                wake + 18 * 64,
                Offer::NONE,
                false
            ))
        );
    }
}

#[test]
fn ei_acceptance_and_withdrawn_vector() {
    let offer = Offer {
        level: 3,
        vector: 0x30,
        id: 42,
        dma: false,
    };
    let mut ram = Ram {
        offer,
        withdrawn: true,
        ..Ram::EMPTY
    };
    for a in 0..10 {
        ram.write(a, 0);
    }
    ram.write(0, 6);
    ram.write(1, 3);
    for n in 0..4 {
        ram.write(0xff_ff28 + n, 0);
    }
    ram.write(0xff_ff28, 8);
    let mut cpu = Cpu::default();
    cpu.set_gear(0);
    let (image, events, regs) = script(&cpu, ram, &[Stop::Retired, Stop::Entry]);
    assert!(events.contains(&Event::Stop(Stop::Retired, 20, offer, false)));
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Event::Ack(..)))
            .count(),
        1
    );
    assert!(events.contains(&Event::Ack(offer, 68)));
    assert_eq!(image.ram.read(0xfb), Some(0xb8));
    assert_eq!(image.ram.read(0xfc), Some(2));
    assert_eq!((regs.sr, regs.pc, regs.intnest), (0xc800, 8, 1));
}

#[test]
fn interrupted_and_final_repeat_stack_distinct_pcs() {
    let offer = Offer {
        level: 7,
        vector: 0x20,
        id: 21,
        dma: false,
    };
    for count in [1, 2] {
        let mut regs = Registers::COLD;
        regs.banks[0] = [0, count, 0x200, 0x300];
        let mut cpu = Cpu::new(regs);
        cpu.set_gear(0);
        let mut ram = Ram {
            offer,
            ..Ram::EMPTY
        };
        for a in 0..10 {
            ram.write(a, 0);
        }
        ram.write(0, 0x83);
        ram.write(1, 0x11);
        ram.write(0x300, 42);
        for n in 0..4 {
            ram.write(0xff_ff20 + n, 0);
        }
        let stop = if count == 1 {
            Stop::Retired
        } else {
            Stop::Element
        };
        let (image, events, _) = script(&cpu, ram, &[stop, Stop::Entry]);
        assert_eq!(image.ram.read(0x200), Some(42));
        assert_eq!(image.ram.read(0xfc), Some(if count == 1 { 2 } else { 0 }));
        let edge = if count == 1 { 36 } else { 32 };
        assert!(events.contains(&Event::Poll(edge)));
        let mut after = events.iter().skip_while(|e| **e != Event::Poll(edge));
        let next = after
            .find_map(|e| {
                if let Event::Start(req) = e {
                    Some(req)
                } else {
                    None
                }
            })
            .unwrap();
        if count == 2 {
            assert_eq!((next.kind, next.address), (Kind::Refill, 0));
        }
    }
}
