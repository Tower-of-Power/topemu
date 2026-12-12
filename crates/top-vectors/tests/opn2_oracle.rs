// SPDX-License-Identifier: MPL-2.0
//! Read-only TPOT v1 lockstep, independently of the MD board.
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};
use top_opn2::{Config, CsmTrigger, Opn2, SLOT_TICKS};

const MANIFEST: &str = include_str!("../../../corpus/oracles/opn2.sha256");
const SCRIPTS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../corpus/oracles/scripts/opn2"
);

#[derive(Default)]
struct Comparison {
    rows: [[usize; 2]; 3],
    first: BTreeMap<(&'static str, usize), (u32, i64, i64)>,
}

struct Row<'a> {
    expected: &'a [u8],
    rest: &'a [u8],
    cmp: &'a mut Comparison,
    kind: usize,
    different: bool,
}

impl<'a> Row<'a> {
    fn new(expected: &'a [u8], cmp: &'a mut Comparison, kind: usize) -> Self {
        Self {
            expected,
            rest: expected,
            cmp,
            kind,
            different: false,
        }
    }

    fn field<const N: usize>(&mut self, name: &'static str, index: usize, value: [u8; N]) {
        let expected = take(&mut self.rest);
        if value != expected {
            let decode = |bytes: [u8; N]| {
                let mut padded = [0; 8];
                padded[..N].copy_from_slice(&bytes);
                i64::from_le_bytes(padded)
            };
            self.cmp.first.entry((name, index)).or_insert_with(|| {
                let clock = u32::from_le_bytes(self.expected[..4].try_into().unwrap());
                (clock, decode(expected), decode(value))
            });
            self.different = true;
        }
    }

    fn byte(&mut self, name: &'static str, value: impl Into<u8>) {
        self.field(name, 0, [value.into()]);
    }

    fn finish(self) {
        assert!(self.rest.is_empty());
        self.cmp.rows[self.kind][usize::from(self.different)] += 1;
    }
}

fn take<const N: usize>(bytes: &mut &[u8]) -> [u8; N] {
    let (head, tail) = bytes.split_first_chunk().expect("truncated TPOT");
    *bytes = tail;
    *head
}

fn pin_row(mut row: Row<'_>, chip: &Opn2, clock: u32, pins: [i16; 2]) {
    let s = chip.state();
    let slot = if clock == 0 { 255 } else { (s.slot + 23) % 24 };
    row.field("clock", 0, clock.to_le_bytes());
    row.field("left", 0, pins[0].to_le_bytes());
    row.field("right", 0, pins[1].to_le_bytes());
    row.field("held", 0, s.held.to_le_bytes());
    row.byte("busy", s.host.busy);
    row.byte("A flag", s.timer_a.flag);
    row.byte("B flag", s.timer_b.flag);
    row.byte("IRQ", chip.irq());
    row.byte("slot", slot);
    row.byte("channel", if clock == 0 { 0 } else { slot % 6 });
    row.byte("Q", s.q);
    row.byte("AM", s.am);
    row.byte("PM", s.pm);
    row.byte("mode", s.timer_control >> 6);
    row.byte("DAC enable", s.dac_enabled);
    row.byte("busy count", s.host.busy_count);
    row.field("A count", 0, s.timer_a.count.to_le_bytes());
    row.byte("B count", s.timer_b.count.to_le_bytes()[0]);
    row.byte("B divider", s.b_divider);
    row.field("EG timer", 0, s.eg.timer.to_le_bytes());
    row.byte("LFO divider", s.divider);
    row.byte("CSM enabled", s.timer_control >> 6 == 2);
    // TPOT samples the TEST pin after the row's slot has completed.
    row.byte("TEST pin", chip.test_output());
    row.byte("CSM pulse", s.csm_pulse);
    row.finish();
}

fn snapshot(mut row: Row<'_>, chip: &Opn2, clock: u32) {
    let s = chip.state();
    let slot = if clock == 0 { 255 } else { (s.slot + 23) % 24 };
    row.field("snap clock", 0, clock.to_le_bytes());
    row.byte("snap slot", slot);
    row.byte("snap channel", if clock == 0 { 0 } else { slot % 6 });
    row.byte("snap Q", s.q);
    row.byte("LFO mask", if s.lfo_reg & 8 == 0 { 0_u8 } else { 127_u8 });
    row.byte("snap mode", s.timer_control >> 6);
    row.byte("snap CSM enabled", s.timer_control >> 6 == 2);
    row.byte("snap CSM pulse", s.csm_pulse);
    row.byte("snap DAC enable", s.dac_enabled);
    macro_rules! array {
        ($name:literal, $items:expr, $item:ident => $value:expr) => {
            for (i, $item) in $items.iter().enumerate() {
                row.field($name, i, $value);
            }
        };
    }
    array!("level", s.operators, op => op.level.to_le_bytes());
    array!("attenuation", s.operators, op => op.attenuation.to_le_bytes());
    array!("stage", s.operators, op => [op.stage as u8]);
    array!("effective key", s.operators, op => [u8::from(op.key)]);
    array!("CSM key", s.operators, op => [u8::from(op.csm)]);
    array!("SSG direction", s.operators, op => [u8::from(op.ssg_direction)]);
    array!("SSG inversion", s.operators, op => [u8::from(op.ssg_invert)]);
    array!("SSG hold", s.operators, op => [u8::from(op.ssg_hold)]);
    array!("SSG code", s.operators, op => [op.ssg]);
    array!("phase", s.operators, op => op.phase.to_le_bytes());
    array!("increment", s.operators, op => op.increment.to_le_bytes());
    array!("operator", s.operators, op => op.result.to_le_bytes());
    array!("published", s.channels, ch => ch.published.to_le_bytes());
    array!("accumulator", s.channels, ch => ch.accumulator.to_le_bytes());
    for (i, ch) in s.channels.iter().enumerate() {
        for (j, value) in ch.feedback_history.into_iter().enumerate() {
            row.field("feedback history", 2 * i + j, value.to_le_bytes());
        }
    }
    array!("FNUM", s.channels, ch => (ch.pitch & 2047).to_le_bytes());
    array!("special FNUM", s.channels, ch => (ch.special_pitch & 2047).to_le_bytes());
    array!("block", s.channels, ch => [(ch.pitch >> 11).to_le_bytes()[0]]);
    array!("algorithm", s.channels, ch => [ch.algorithm]);
    array!("feedback", s.channels, ch => [ch.feedback]);
    array!("TL", s.operators, op => [op.tl]);
    array!("SL", s.operators, op => [if op.sl_rr >> 4 == 15 {31} else {op.sl_rr >> 4}]);
    array!("MUL", s.operators, op => [(2 * (op.dt_mul & 15)).max(1)]);
    array!("DT", s.operators, op => [op.dt_mul >> 4]);
    array!("AR", s.operators, op => [op.ks_ar & 31]);
    array!("DR", s.operators, op => [op.am_dr & 31]);
    array!("SR", s.operators, op => [op.sr]);
    array!("RR", s.operators, op => [op.sl_rr & 15]);
    array!("KS", s.operators, op => [op.ks_ar >> 6]);
    array!("AM gate", s.operators, op => [op.am_dr >> 7]);
    array!("pan", s.channels, ch => [ch.pan]);
    row.field("PCM", 0, s.dac.to_le_bytes());
    row.field("A preload", 0, s.timer_a.preload.to_le_bytes());
    row.byte("B preload", s.timer_b.preload.to_le_bytes()[0]);
    row.byte("pad", 0_u8);
    row.finish();
}

struct Replay<'a> {
    chip: Opn2,
    pins: &'a [u8],
    snaps: &'a [u8],
    events: &'a [u8],
    clock: u32,
    snap_every: u32,
    record: bool,
    cmp: Comparison,
}

impl Replay<'_> {
    fn observe(&mut self, pins: [i16; 2]) {
        if !self.record {
            return;
        }
        let row = take::<32>(&mut self.pins);
        pin_row(
            Row::new(&row, &mut self.cmp, 0),
            &self.chip,
            self.clock,
            pins,
        );
        if self.snap_every != 0 && self.clock % self.snap_every == 0 {
            let row = take::<858>(&mut self.snaps);
            snapshot(Row::new(&row, &mut self.cmp, 1), &self.chip, self.clock);
        }
    }

    fn event(&mut self, kind: u8, port: u8, data: u8) {
        let row = take::<8>(&mut self.events);
        assert_eq!(row[..4], self.clock.to_le_bytes());
        assert_eq!(row[4..7], [kind, port, data]);
        if kind == 2 {
            let value = self.chip.read(port);
            let mut compare = Row::new(&row, &mut self.cmp, 2);
            compare.rest = &row[7..];
            compare.field("read", usize::from(port), [value]);
            compare.finish();
        } else {
            assert_eq!(row[7], 0);
        }
    }

    fn reset(&mut self) {
        self.clock = 0;
        self.chip = Opn2::new(*top_state::Stateful::config(&self.chip));
        self.event(3, 0, 0);
        self.observe([0, 0]);
    }

    fn run(&mut self, script: &str) {
        self.reset(); // The capture opens with a reset before the first command.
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
                    word.parse::<u32>().unwrap()
                }
            };
            let byte = |n| u8::try_from(n).unwrap();
            match command {
                "id" | "chip" | "mode" | "snap" => (),
                "reset" => self.reset(),
                "pin" => self.record = words.next().unwrap() == "on",
                "write" => {
                    let port = byte(number());
                    let value = byte(number());
                    self.event(1, port, value);
                    self.chip.write(port, value);
                }
                "read" => self.event(2, byte(number()), 0),
                "testpin" => {
                    let high = byte(number());
                    self.event(6, 0, high);
                    self.chip.set_test_input(high != 0);
                }
                "run" => {
                    let mut pins = [0, 0];
                    for _ in 0..number() {
                        self.chip.advance(u64::from(SLOT_TICKS), |out| pins = out);
                        self.clock += 1;
                        self.observe(pins);
                    }
                }
                _ => panic!("unknown TPOT command {command}"),
            }
        }
        assert!(self.pins.is_empty() && self.snaps.is_empty() && self.events.is_empty());
    }
}

fn replay(bytes: &[u8], script: &str) -> Comparison {
    assert_eq!(&bytes[..8], b"TPOT\x01\0\x02\0");
    assert_eq!(&bytes[16..20], &[42, 0, 0, 0]);
    let config = match bytes[8..12] {
        [0, 0, 0, 0] => Config {
            all_status_ports: false,
            ..Config::YM3438
        },
        [1, 0, 0, 0] => Config {
            csm_trigger: CsmTrigger::LoadAndOverflow,
            ..Config::YM2612
        },
        [2, 0, 0, 0] => Config::YM3438,
        _ => panic!("unknown OPN2 profile"),
    };
    let count = |offset| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
    let pins_end = 128 + 32 * count(20);
    let snaps_end = pins_end + 858 * count(24);
    assert_eq!(bytes.len(), snaps_end + 8 * count(28));
    let mut replay = Replay {
        chip: Opn2::new(config),
        pins: &bytes[128..pins_end],
        snaps: &bytes[pins_end..snaps_end],
        events: &bytes[snaps_end..],
        clock: 0,
        snap_every: u32::from(u16::from_le_bytes(bytes[120..122].try_into().unwrap())),
        record: true,
        cmp: Comparison::default(),
    };
    replay.run(script);
    replay.cmp
}

#[test]
fn opn2_tpot_lockstep() {
    let Some(root) = std::env::var_os("TOP_CORPUS_DIR") else {
        eprintln!("OPN2 oracles skipped (TOP_CORPUS_DIR unset)");
        return;
    };
    let root = Path::new(&root).join("oracles/opn2");
    let only = std::env::var("TOP_OPN2_TRACE").unwrap_or_default();
    let mut failures = 0;
    let mut checked = 0;
    for line in MANIFEST.lines().filter(|line| !line.starts_with('#')) {
        let (hash, name) = line.split_once("  ").unwrap();
        if !name.contains(&only) {
            continue;
        }
        let bytes = fs::read(root.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(format!("{:x}", Sha256::digest(&bytes)), hash, "{name}");
        let (id, _) = name.split_once('.').unwrap();
        let script = fs::read_to_string(Path::new(SCRIPTS).join(format!("{id}.txt"))).unwrap();
        let result = replay(&bytes, &script);
        println!(
            "{name}  exact/mismatch (pin, snapshot, reads) {:?}",
            result.rows
        );
        if !result.first.is_empty() {
            failures += 1;
            if !only.is_empty() {
                for ((field, index), (clock, expected, got)) in result.first {
                    println!("  {field}[{index}] at {clock}: expected {expected:#x}, got {got:#x}");
                }
            }
        }
        checked += 1;
    }
    if only.is_empty() {
        assert_eq!(checked, 35);
    }
    assert!(checked != 0, "no matching OPN2 traces");
    assert_eq!(failures, 0, "traces with mismatches");
}

/// Run with `cargo test --release -p top-vectors --test opn2_oracle pin_cost -- --ignored --nocapture`.
#[test]
#[ignore = "host timing measurement"]
fn pin_cost() {
    use std::{hint::black_box, time::Instant};
    const SLOTS: u32 = 24 * 200_000;

    for config in [Config::YM2612, Config::YM3438] {
        let mut chip = Opn2::new(config);
        let mut write = |bank: u8, address: u8, value: u8| {
            chip.write(2 * bank, address);
            chip.advance(u64::from(SLOT_TICKS), |_| ());
            chip.write(2 * bank + 1, value);
            chip.advance(24 * u64::from(SLOT_TICKS), |_| ());
        };
        // Six sounding channels, each with four keyed operators.
        for bank in 0..2 {
            for channel in 0..3 {
                for offset in [0, 4, 8, 12] {
                    write(bank, 0x30 + offset + channel, 1 + (offset >> 2));
                    write(bank, 0x50 + offset + channel, 31);
                }
                write(bank, 0xb0 + channel, 0x38 + 3 * bank + channel);
                write(bank, 0xa4 + channel, 0x21);
                write(bank, 0xa0 + channel, 0x72 + 11 * channel);
                write(0, 0x28, 0xf0 + 4 * bank + channel);
            }
        }
        let start = Instant::now();
        chip.advance(u64::from(SLOTS) * u64::from(SLOT_TICKS), |value| {
            black_box(value);
        });
        let ns_per_sample = start.elapsed().as_secs_f64() * 1e9 / f64::from(SLOTS);
        println!(
            "{:?}: {ns_per_sample:.1} ns/stereo slot sample, {:.1} ns/24-slot FM frame",
            config.variant,
            24.0 * ns_per_sample,
        );
    }
}
