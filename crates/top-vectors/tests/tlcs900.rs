// SPDX-License-Identifier: MPL-2.0
//! ADR-0019 CPU1 oracle scope. MAME observations are single-source.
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
}
impl Ram {
    pub const EMPTY: Self = Self {
        address: [0; 32],
        data: [0; 32],
        len: 0,
        phase: 0,
        req: Request::IDLE,
        mame: false,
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
    fn descriptor(&self, _: u32) -> Descriptor {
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
        assert_eq!(self.ram.phase, 1);
        assert_eq!(self.ram.req, r);
        self.ram.phase = 2;
        Grant::Granted {
            end: r.start + u64::from(r.states),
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
                assert!(self.ram.mame && r.kind == Kind::Refill, "unspecified {r:?}");
                data.unspecified |= 1 << n;
                0
            };
            data.value |= u16::from(value) << (8 * n);
            if !matches!(r.kind, Kind::Refill | Kind::Demand) {
                self.events.push(Event::Byte(Access {
                    address,
                    kind: if r.write { "write" } else { "read" }.into(),
                    value,
                }));
            }
        }
        self.events.push(Event::Finish(end, data));
        Some(data)
    }
    fn sample(&mut self, edge: u64) -> Offer {
        self.events.push(Event::Sample(edge));
        Offer::NONE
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
    const VERSION: u16 = 1;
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
        if s.ram.len > 32 || s.ram.phase > 4 {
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
            behaviour_epoch: 1,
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
    let mut m = fresh(
        Rig {
            cpu: Cpu::new(regs),
            ram,
        },
        1,
    );
    let mut scratch = Scratch::new(Image::COLD);
    let mut wire = vec![0; size_bound(&m)];
    let mut events = vec![];
    let mut bound = if mode == Mode::Straight { 1025 } else { 0 };
    let mut seed = 0x9e37_79b9u32;
    for id in 2..10000 {
        let rig = &mut m.sys;
        let mut port = Port {
            ram: &mut rig.ram,
            events: &mut events,
        };
        let stop = rig.cpu.advance(&mut port, bound);
        match stop {
            Stop::Retired => {
                assert!(rig.cpu.time() <= 1024);
                events.push(Event::Poll(rig.cpu.poll().0));
                let mut image = Image::COLD;
                rig.save_scalars(&mut image);
                return (image, events, *rig.cpu.registers());
            }
            Stop::Bound => {
                assert!(bound < 1025, "seed budget exceeded");
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                bound = (bound
                    + if mode == Mode::Random {
                        1 + u64::from(seed >> 29)
                    } else {
                        1
                    })
                .min(1025);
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
        if !v.get("bus_events").unwrap().is_null() {
            let mut taps = vec![];
            for e in v["bus_events"].as_array().unwrap() {
                assert!(e.get("cycle").unwrap().is_null());
                let a: Access = serde_json::from_value(e.clone()).unwrap();
                assert!(a.address < 1 << 24 && matches!(a.kind.as_str(), "read" | "write"));
                match e["region"].as_str().unwrap() {
                    "data" => taps.push(a),
                    "instruction-stream" => {}
                    region => panic!("unclassified {region}"),
                }
            }
            assert_eq!(data, taps, "{id} {mode:?}");
        }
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
