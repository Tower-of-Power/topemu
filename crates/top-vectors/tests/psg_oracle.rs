// SPDX-License-Identifier: MPL-2.0
//! Replays PSG TPOT v1 event records and checks every captured field.
//! PCM is compared at the chip's integer resolution (one milli-level).
#![allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]

use std::path::Path;

use sha2::{Digest, Sha256};
use top_psg::{MASTER_TICKS_PER_INPUT, Psg, PsgConfig, PsgView, Variant};
use top_state::Stateful;

const HEADER: usize = 128;
const PIN: usize = 40;
const EVENT: usize = 8;

fn word(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn long(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn row_view(row: &[u8]) -> PsgView {
    PsgView {
        packed_attenuation: word(row, 8),
        lfsr: word(row, 10),
        periods: std::array::from_fn(|i| word(row, 12 + i * 2)),
        counters: std::array::from_fn(|i| word(row, 18 + i * 2)),
        atten: row[26..30].try_into().unwrap(),
        polarity: [8, 4, 2].map(|mask| row[30] & mask != 0),
        signs: row[30],
        noise_ctrl: row[31],
        latched: row[32],
        visit: row[33],
        overflow: row[34],
        visit_index: row[35],
        flags: row[36],
        noise_clock: row[37] != 0,
        gate: row[38],
        noise_output: row[39] != 0,
    }
}

struct Replay<'a> {
    psg: Psg,
    rows: std::slice::ChunksExact<'a, u8>,
    events: std::slice::ChunksExact<'a, u8>,
    clock: u32,
    record: bool,
    mismatches: usize,
    reads: usize,
}

impl Replay<'_> {
    fn event(&mut self, kind: u8, payload: Option<[u8; 2]>) {
        let event = self.events.next().expect("missing PSG event");
        assert_eq!(long(event, 0), self.clock);
        assert_eq!(event[4..6], [kind, 0]);
        if let Some(payload) = payload {
            assert_eq!(event[6..8], payload);
        } else {
            self.reads += 1;
            assert_eq!(
                self.psg.read_attenuation(),
                word(event, 6),
                "PSG model read at clock {}",
                self.clock
            );
        }
    }

    fn observe(&mut self) {
        if !self.record {
            return;
        }
        let row = self.rows.next().expect("missing PSG pin row");
        assert_eq!(long(row, 0), self.clock);
        let expected = f32::from_bits(long(row, 4)) * 1000.0;
        let milli = expected.round();
        assert!(
            (expected - milli).abs() <= 0.001,
            "PCM off milli-level grid"
        );
        let actual = self.psg.view();
        let expected = row_view(row);
        let output = self.psg.output_milli();
        if actual != expected || output != milli as i32 {
            if self.mismatches < 4 {
                eprintln!(
                    "  clock {}: expected {expected:?}, stem {milli}; got {actual:?}, stem {output}",
                    self.clock
                );
            }
            self.mismatches += 1;
        }
    }

    fn reset(&mut self) {
        self.clock = 0;
        self.event(3, Some([0, 0]));
        self.psg.reset();
        self.observe();
    }

    fn run(&mut self, script: &str) {
        self.reset(); // Capture starts with an implicit reset.
        for line in script.lines() {
            let mut words = line.split('#').next().unwrap().split_whitespace();
            let Some(command) = words.next() else {
                continue;
            };
            let mut number = || {
                let word = words.next().unwrap();
                if let Some(hex) = word.strip_prefix("0x") {
                    u32::from_str_radix(hex, 16).unwrap()
                } else {
                    word.parse().unwrap()
                }
            };
            match command {
                "id" | "chip" | "snap" => (),
                "pin" => self.record = words.next().unwrap() == "on",
                "reset" => self.reset(),
                "run" => {
                    let clocks = number();
                    let mut span = Psg::power_on(*self.psg.config());
                    span.load_scalars(self.psg.state());
                    span.advance_master_ticks(u64::from(clocks) * MASTER_TICKS_PER_INPUT);
                    for _ in 0..clocks {
                        self.psg.advance_master_ticks(MASTER_TICKS_PER_INPUT);
                        self.clock += 1;
                        self.observe();
                    }
                    assert_eq!(self.psg.state(), span.state(), "span to {}", self.clock);
                }
                "write" => {
                    let byte = u8::try_from(number()).unwrap();
                    self.event(1, Some([byte, 0]));
                    self.psg.write(byte);
                }
                "read" => self.event(2, None),
                "ic" => {
                    let level = u8::try_from(number()).unwrap();
                    self.event(4, Some([level, 0]));
                    self.psg.set_ic(level != 0);
                }
                "test" => {
                    let word = u16::try_from(number()).unwrap();
                    self.event(5, Some(word.to_le_bytes()));
                    self.psg.set_test_word(word);
                }
                _ => panic!("unknown PSG command {command}"),
            }
        }
        assert_eq!(self.rows.len(), 0, "unused PSG pin rows");
        assert_eq!(self.events.len(), 0, "unused PSG events");
    }
}

fn compare_trace(bytes: &[u8], script: &str) -> (usize, usize, usize) {
    assert_eq!(&bytes[0..4], b"TPOT");
    assert_eq!(word(bytes, 4), 1, "trace version");
    assert_eq!(word(bytes, 6), 1, "PSG trace");
    assert_eq!(word(bytes, 16), 15, "master clocks per PSG clock");
    assert_eq!(long(bytes, 24), 0, "PSG has no snapshot rows");
    let pins = long(bytes, 20) as usize;
    let events = long(bytes, 28) as usize;
    assert_eq!(bytes.len(), HEADER + pins * PIN + events * EVENT);

    let (rows, events) = bytes[HEADER..].split_at(pins * PIN);
    let mut replay = Replay {
        psg: Psg::power_on(PsgConfig {
            variant: Variant::SegaVdp,
        }),
        rows: rows.chunks_exact(PIN),
        events: events.chunks_exact(EVENT),
        clock: 0,
        record: true,
        mismatches: 0,
        reads: 0,
    };
    replay.run(script);
    (pins - replay.mismatches, replay.mismatches, replay.reads)
}

#[test]
fn psg_oracle_traces() {
    let Some(root) = std::env::var_os("TOP_CORPUS_DIR") else {
        eprintln!("TOP_CORPUS_DIR unset. PSG oracle gate skipped.");
        return;
    };
    let manifest = include_str!("../../../corpus/oracles/psg.sha256");
    let dir = Path::new(&root).join("oracles/psg");
    let scripts = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../corpus/oracles/scripts/psg"
    ));
    let mut failures = 0;
    let mut checked = 0;
    for line in manifest
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        let (hash, name) = line.split_once("  ").unwrap();
        let bytes = std::fs::read(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(format!("{:x}", Sha256::digest(&bytes)), hash, "{name}");
        let id = name.strip_suffix(".tpot").unwrap();
        let script = std::fs::read_to_string(scripts.join(format!("{id}.txt"))).unwrap();
        eprintln!("{name}");
        let (exact, mismatch, reads) = compare_trace(&bytes, &script);
        eprintln!("  {exact} exact pin rows, {mismatch} mismatched, {reads} model reads exact");
        checked += 1;
        failures += usize::from(mismatch != 0);
    }
    assert_eq!(checked, 15);
    assert_eq!(failures, 0, "PSG traces with mismatches");
}
