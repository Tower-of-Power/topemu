// SPDX-License-Identifier: MPL-2.0
//! YM2413 TPOT v1 comparison. The stimulus and capture are private corpus
//! data and are loaded only when `TOP_CORPUS_DIR` is set.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use sha2::{Digest, Sha256};
use top_state::{Pod, Put};
use top_ym2413::Ym2413;

const MANIFEST: &str = include_str!("../../../corpus/oracles/opll.sha256");
struct Image(Vec<u8>);

impl Put for Image {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

const HEADER: usize = 128;
const ROW: usize = 12;
const EVENT: usize = 8;

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 31
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn valid_digest(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn clock(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[..4].try_into().unwrap())
}

fn script(source: &str, id: &str) -> (u32, Vec<[u8; EVENT]>) {
    let source = source.trim_end_matches('\n');
    assert!(!source.contains('\r'));
    let mut lines = source
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    assert_eq!(lines.next(), Some(format!("id {id}").as_str()));
    assert_eq!(lines.next(), Some("chip ym2413"));
    assert_eq!(lines.next(), Some("snap 0"));
    let mut events = Vec::new();
    let mut last_time = 0;
    let mut last_order = 0;
    let mut seen = 0;
    while let Some(line) = lines.next() {
        if let Some(end) = line.strip_prefix("end ") {
            let end: u32 = end.parse().unwrap();
            assert_eq!(end % 4, 0);
            assert!(events.is_empty() || last_time < end);
            assert!(lines.next().is_none());
            return (end, events);
        }
        let mut words = line.split_whitespace();
        assert_eq!(words.next(), Some("at"));
        let time: u32 = words.next().unwrap().parse().unwrap();
        let kind = match words.next().unwrap() {
            "address" => 1,
            "data" => 2,
            "reset" => 3,
            "note" => 4,
            word => panic!("unknown event {word}"),
        };
        let value = match kind {
            1 | 2 => {
                let value = words.next().unwrap();
                if let Some(hex) = value.strip_prefix("0x") {
                    assert_eq!(hex.len(), 2);
                    u8::from_str_radix(hex, 16).unwrap()
                } else {
                    value.parse().unwrap()
                }
            }
            3 => 0,
            _ => {
                assert!(words.next().is_some(), "note without text");
                words.by_ref().for_each(drop);
                0
            }
        };
        assert!(words.next().is_none());
        let order = [0, 1, 2, 0, 3][usize::from(kind)];
        assert!((time, order) >= (last_time, last_order));
        if time / 4 != last_time / 4 {
            seen = 0;
        }
        if kind != 4 {
            assert_eq!(seen & (1 << kind), 0);
            seen |= 1 << kind;
        }
        last_time = time;
        last_order = order;
        let [a, b, c, d] = time.to_le_bytes();
        events.push([a, b, c, d, kind, value, 0, 0]);
    }
    panic!("missing end");
}

fn header(id: &str, end: u32, events: usize) -> [u8; HEADER] {
    let mut bytes = [0; HEADER];
    bytes[..8].copy_from_slice(b"TPOT\x01\x00\x03\x00");
    bytes[12..16].copy_from_slice(&3_579_545_u32.to_le_bytes());
    bytes[16] = 4;
    bytes[20..24].copy_from_slice(&(end / 4 + 1).to_le_bytes());
    bytes[28..32].copy_from_slice(&u32::try_from(events).unwrap().to_le_bytes());
    bytes[32..32 + id.len()].copy_from_slice(id.as_bytes());
    bytes[64..74].copy_from_slice(b"nuked-opll");
    bytes[80..120].copy_from_slice(b"1269cf5a783b65583b50fa2464d08be75830aaa0");
    bytes
}

#[derive(Clone, Copy)]
enum Action {
    Skip,
    Replace(i16),
}

struct Exception<'a> {
    digest: &'a str,
    id: &'a str,
    clock: u32,
    pins: [bool; 2],
    action: Action,
}

fn exceptions(source: &str) -> Vec<Exception<'_>> {
    source
        .split("\n\n")
        .map(str::trim)
        .filter(|record| !record.is_empty())
        .map(|record| {
            let mut fields = BTreeMap::new();
            for line in record.lines() {
                let (name, value) = line.split_once(": ").unwrap();
                assert!(!value.is_empty() && fields.insert(name, value).is_none());
            }
            let digest = fields.remove("sha256").unwrap();
            let id = fields.remove("script").unwrap();
            let clock: u32 = fields.remove("clock").unwrap().parse().unwrap();
            assert!(valid_digest(digest) && valid_id(id) && clock % 4 == 0);
            let pins = match fields.remove("pin").unwrap() {
                "MO" => [true, false],
                "RO" => [false, true],
                "both" => [true, true],
                _ => panic!("invalid exception pin"),
            };
            let action = match fields.remove("action").unwrap() {
                "skip" => Action::Skip,
                "replace" => Action::Replace(fields.remove("value").unwrap().parse().unwrap()),
                _ => panic!("invalid exception action"),
            };
            fields.remove("evidence").unwrap();
            let unknown = fields.remove("unknown").unwrap();
            assert!(
                unknown == "none"
                    || unknown
                        .strip_prefix("U-")
                        .is_some_and(|s| { s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit()) })
            );
            assert!(fields.is_empty());
            Exception {
                digest,
                id,
                clock,
                pins,
                action,
            }
        })
        .collect()
}

fn index_exceptions(
    id: &str,
    end: u32,
    exceptions: &[&Exception<'_>],
) -> BTreeMap<u32, [Option<Action>; 2]> {
    let mut by_row = BTreeMap::new();
    for exception in exceptions {
        assert!(exception.clock <= end, "stale exception for {id}");
        let at = by_row.entry(exception.clock).or_insert([None; 2]);
        for (pin, active) in at.iter_mut().zip(exception.pins) {
            if active {
                assert!(
                    pin.replace(exception.action).is_none(),
                    "overlapping exceptions for {id}"
                );
            }
        }
    }

    by_row
}

fn step_events<'a>(events: impl Iterator<Item = &'a [u8; EVENT]>) -> (bool, [Option<u8>; 2]) {
    let mut reset = false;
    let mut writes = [None; 2];
    for event in events {
        match event[4] {
            1 | 2 => writes[usize::from(event[4] - 1)] = Some(event[5]),
            3 => reset = true,
            _ => (),
        }
    }
    (reset, writes)
}

fn compare_pins(
    id: &str,
    digest: &str,
    row: &[u8],
    observed: [i16; 2],
    actions: Option<&[Option<Action>; 2]>,
    mismatches: &mut usize,
) {
    let row_clock = clock(row);
    let [mo, ro] = [4, 6].map(|n| i16::from_le_bytes(row[n..n + 2].try_into().unwrap()));
    let mut expected = [mo, ro].map(Some);

    if let Some(actions) = actions {
        for (value, action) in expected.iter_mut().zip(actions) {
            match action {
                Some(Action::Skip) => *value = None,
                Some(Action::Replace(replacement)) => *value = Some(*replacement),
                None => (),
            }
        }
    }
    for (pin, (expected, observed)) in ["MO", "RO"]
        .into_iter()
        .zip(expected.into_iter().zip(observed))
    {
        if let Some(expected) = expected.filter(|&value| value != observed) {
            if *mismatches < 4 {
                eprintln!(
                    "{digest} {id} clock {row_clock} producing slot {} {pin}: expected {expected}, observed {observed}",
                    row[9]
                );
            }
            *mismatches += 1;
        }
    }
}

fn run_trace(dir: &Path, digest: &str, id: &str, exceptions: &[&Exception<'_>]) -> usize {
    let trace = fs::read(dir.join(format!("{id}.ym2413.tpot"))).unwrap();
    assert_eq!(format!("{:x}", Sha256::digest(&trace)), digest, "{id}");
    let source = fs::read_to_string(dir.join("scripts").join(format!("{id}.txt"))).unwrap();
    let (end, events) = script(&source, id);
    let pin_count = usize::try_from(end / 4 + 1).unwrap();
    let pin_end = HEADER + pin_count * ROW;
    assert_eq!(trace.len(), pin_end + EVENT * events.len(), "{id}");
    assert_eq!(trace[..HEADER], header(id, end, events.len()), "{id}");
    assert!(
        trace[pin_end..].chunks_exact(EVENT).eq(events.iter()),
        "{id}"
    );

    let exceptions_by_row = index_exceptions(id, end, exceptions);
    let save_clock = (id == "continuation-window").then(|| {
        let marker = events
            .iter()
            .find(|event| event[4] == 4)
            .expect("missing save marker");
        clock(marker) / 4 * 4
    });
    let mut event = events.iter().peekable();
    let mut chip = Ym2413::default();
    let mut since_reset = 0;
    let mut mismatches = 0;
    let mut continuation = None;
    let mut resumed_steps = 0;
    for (i, row) in trace[HEADER..pin_end].chunks_exact(ROW).enumerate() {
        let row_clock = u32::try_from(i).unwrap() * 4;
        assert_eq!(clock(row), row_clock, "{id}");
        assert_eq!(row[10..12], [0, 0], "{id} at {row_clock}");
        let observed = if i == 0 {
            assert_eq!(row[8..10], [0xff; 2]);
            [0; 2]
        } else {
            let (reset, writes) = step_events(std::iter::from_fn(|| {
                event.next_if(|e| clock(*e) < row_clock)
            }));
            if reset {
                chip.reset();
                since_reset = 0;
            }
            if let Some(addr) = writes[0] {
                chip.write_address(addr);
            }
            if let Some(data) = writes[1] {
                chip.write_data(data);
            }
            let slot = u8::try_from(since_reset % 18).unwrap();
            let producer = if since_reset == 0 {
                0xff
            } else {
                (slot + 14) % 18
            };
            assert_eq!(row[8..10], [slot, producer], "{id} at {row_clock}");
            assert_eq!(chip.step(), slot);
            since_reset += 1;
            if save_clock == Some(row_clock - 4) {
                let mut bytes = Image(Vec::with_capacity(Ym2413::WIRE_LEN));
                chip.put(&mut bytes);
                let mut restored = Ym2413::default();
                let mut input = bytes.0.as_slice();
                restored.get(&mut input).unwrap();
                assert!(input.is_empty());
                assert!(restored.valid());
                continuation = Some((restored, 36));
            }
            let pins = chip.clock();
            if let Some((restored, left)) = &mut continuation {
                assert!(!reset && writes == [None; 2]);
                assert_eq!(restored.clock(), pins);
                assert_eq!(restored, &chip);
                resumed_steps += 1;
                *left -= 1;
                if *left == 0 {
                    continuation = None;
                }
            }
            pins
        };

        compare_pins(
            id,
            digest,
            row,
            observed,
            exceptions_by_row.get(&row_clock),
            &mut mismatches,
        );
    }
    assert!(event.next().is_none());
    assert!(continuation.is_none());
    assert_eq!(resumed_steps, if save_clock.is_some() { 36 } else { 0 });
    eprintln!("{id}: {pin_count} rows, {mismatches} pin differences");
    mismatches
}

#[test]
fn ym2413_private_traces() {
    let Some(root) = std::env::var_os("TOP_CORPUS_DIR") else {
        eprintln!("TOP_CORPUS_DIR unset. YM2413 oracle comparisons skipped.");
        return;
    };
    let dir = Path::new(&root).join("oracles/opll");
    if !dir.is_dir() {
        eprintln!("Private OPLL corpus absent. YM2413 oracle comparisons skipped.");
        return;
    }
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/oracles/opll.exceptions.md");
    let source = match fs::read_to_string(path) {
        Ok(source) => source,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => panic!("failed to read trace exceptions: {e}"),
    };
    let exceptions = exceptions(&source);
    let mut used = 0;
    let mut failed = Vec::new();
    let mut ids = BTreeSet::new();
    for line in MANIFEST.lines().filter(|line| !line.starts_with('#')) {
        let (digest, name) = line.split_once("  ").unwrap();
        let id = name.strip_suffix(".ym2413.tpot").unwrap();
        assert!(valid_digest(digest) && valid_id(id) && ids.insert(id));
        let matching: Vec<_> = exceptions
            .iter()
            .filter(|e| e.digest == digest && e.id == id)
            .collect();
        used += matching.len();
        if run_trace(&dir, digest, id, &matching) != 0 {
            failed.push(id);
        }
    }
    assert_eq!(ids.len(), 11);
    assert_eq!(used, exceptions.len(), "stale exception");
    assert!(
        failed.is_empty(),
        "{} of {} failed: {failed:?}",
        failed.len(),
        ids.len()
    );
}
