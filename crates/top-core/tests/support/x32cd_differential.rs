// SPDX-License-Identifier: MPL-2.0
//! C4.2 Play witnesses. All times are local integer edges. The pinned
//! interpreter run and its cases are in testroms/32xcd/README.md, "C4.2
//! differential".
//!
//! The line-end tie is the `line` case: Main's command ends exactly on a line
//! boundary (`command % 10_260 == 0`), so the line cut and the bus effect fall
//! on one edge. The `tie` case is a different one: the gate timer expires on
//! the edge of the Sub synchronization that the first poll forces.
extern crate std;
use super::{MainService, Profile, fixture, tests::build};
use crate::{
    Play, ProfiledPlay, RunOutcome, Time,
    profile::{Hooks, Stage},
};
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use top_bus::CycleReq;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
struct Event {
    who: &'static str,
    at: u64,
    address: u32,
    value: u32,
}

/// More events than any case records. A full recorder fails the test, because
/// a shorter trace could still satisfy the checks on its first events.
const EVENT_LIMIT: usize = 2048;

// Recorded Play command-to-accept intervals in 1/176 MD ticks. The other
// half of each signed expectation lives in the SHA-256-pinned ares trace.
// The control uses the same disc and changes only the Main service cadence.
// `same` is recorded with the SH-2 turn of 200 clocks. The other rows, and the
// edges in `same_line_differential`, still date from the turn of 10 clocks.
const ACCEPT_INTERVALS: [(&str, i128); 8] = [
    ("same", 44_436),
    ("blocked", 40_068),
    ("hold", 40_068),
    ("line", 9_828),
    ("early", 58_716),
    ("tie", 56_532),
    ("late", 54_180),
    ("control", 40_068),
];

#[derive(Default)]
struct Trace {
    events: Vec<Event>,
    dma_held: bool,
    dma_holds: Vec<(u64, Option<u64>)>,
    held_offers: Vec<u64>,
}

// No global sink in the machine or extra scheduler cuts. Record effects in
// presentation order, including a lagging CPU with an earlier local time.
std::thread_local! {
    static TRACE: RefCell<Option<Trace>> = const { RefCell::new(None) };
}

struct TraceGuard;

impl TraceGuard {
    fn start() -> Self {
        TRACE.set(Some(Trace::default()));
        Self
    }

    fn take(self) -> Trace {
        let trace = TRACE.take().unwrap();
        core::mem::forget(self);
        trace
    }
}

impl Drop for TraceGuard {
    fn drop(&mut self) {
        TRACE.set(None);
    }
}

fn recording(events: &[Event]) -> bool {
    !events.is_empty() && events.last().is_none_or(|e| e.address != 0x402a)
}

pub(crate) fn record(who: &'static str, at: u64, address: u32, value: u32) {
    TRACE.with_borrow_mut(|slot| {
        if let Some(trace) = slot {
            if trace.events.is_empty() && (address != 0xa1_2010 || value != 0x1234) {
                return;
            }
            if trace.events.last().is_none_or(|e| e.address != 0x402a) {
                assert!(
                    trace.events.len() < EVENT_LIMIT,
                    "the event recorder is full"
                );
                trace.events.push(Event {
                    who,
                    at,
                    address,
                    value,
                });
                if who == "offer" && trace.dma_held {
                    trace.held_offers.push(at);
                }
            }
        }
    });
}

#[test]
fn recorder_rejects_the_first_event_beyond_capacity() {
    let _guard = TraceGuard::start();
    record("main", 0, 0xa1_2010, 0x1234);
    for _ in 1..EVENT_LIMIT {
        record("offer", 1, 0, 0);
    }
    TRACE.with_borrow(|slot| assert_eq!(slot.as_ref().unwrap().events.len(), EVENT_LIMIT));
    assert!(std::panic::catch_unwind(|| record("offer", 2, 0, 0)).is_err());
}

pub(crate) fn dma_hold(held: bool, at: u64) {
    TRACE.with_borrow_mut(|slot| {
        if let Some(trace) = slot {
            trace.dma_held = held;
            if !recording(&trace.events) {
                return;
            }
            if held {
                trace.dma_holds.push((at, None));
            } else if let Some(last) = trace.dma_holds.last_mut()
                && last.1.is_none()
            {
                last.1 = Some(at);
            }
        }
    });
}

pub(crate) fn bus(who: &'static str, at: u64, req: &CycleReq, data: u32) {
    let addr = req.addr & 0xff_ffff;
    if matches!(addr, 0xa1_2002..=0xa1_2003 | 0xa1_2010 | 0xa1_2020 | 0x20_0000..=0x20_003f |
        0xff_8002..=0xff_8003 | 0xff_8010 | 0xff_8020 | 0xff_8031 | 0x08_0000..=0x08_003f)
    {
        if TRACE.with_borrow(|t| t.as_ref().is_some_and(|t| !t.events.is_empty())) {
            assert_eq!(req.strobes(), (addr & 1 == 0, true));
        }
        record(
            who,
            at,
            addr,
            if req.kind.is_write() { req.data } else { data },
        );
    }
}

pub(crate) fn store(chip: usize, at: u64, op: top_sh7604::isa::Operand) {
    if TRACE.with_borrow(Option::is_some) {
        assert_eq!(chip, 0);
        assert_eq!(op.size, top_bus::Size::Word);
        record("store", at, op.address, op.data);
    }
}

#[derive(Clone, Copy)]
struct Work<'a>(&'a [Cell<u64>; Stage::ALL.len()]);
impl Hooks for Work<'_> {
    type Guard = ();
    const SPLIT_SH: bool = true;
    fn scope(self, _: Stage) {}
    fn work(self, stage: Stage, count: u64) {
        let total = &self.0[stage as usize];
        total.set(total.get() + count);
    }
}

fn verify_work(case: &str, totals: &[Cell<u64>; Stage::ALL.len()], retirements: [u64; 2]) {
    let counts = [
        Stage::ShMaster,
        Stage::ShSlave,
        Stage::Sub68000,
        Stage::CdDrive,
        Stage::XDevices,
    ]
    .map(|s| totals[s as usize].get());
    std::eprintln!("{case} work {counts:?}");
    assert!(counts.iter().all(|n| *n > 0));
    assert_eq!(counts[3..], [4096, 64]);
    assert_eq!(counts[..2], retirements);
}

fn oracle(case: &str) -> std::string::String {
    use sha2::{Digest, Sha256};
    let root = std::path::PathBuf::from(std::env::var_os("TOP_32XCD_FIXTURE_DIR").unwrap());
    let name = alloc::format!("{case}/ares.trace");
    let trace = std::fs::read_to_string(root.join(&name)).expect("run testroms/32xcd/ares.py");
    let line = alloc::format!("{:x}  {name}", Sha256::digest(trace.as_bytes()));
    assert!(
        include_str!("../../../../testroms/32xcd/ares.sha256")
            .lines()
            .any(|entry| entry == line)
    );
    trace
}

// Pin every local edge and the presentation order in addition to the
// semantic comparison. A delayed refill can leave the checksum intact.
fn verify_order(case: &str, events: &[Event]) {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    for e in events {
        let row = alloc::format!(
            "{case} {} {} {:06x} {:04x}\n",
            e.who,
            e.at,
            e.address,
            e.value
        );
        std::eprint!("{row}");
        hash.update(row);
    }
    let entry = alloc::format!("{:x}  {case}/play.trace", hash.finalize());
    assert!(
        include_str!("../../../../testroms/32xcd/play.sha256")
            .lines()
            .any(|l| l == entry),
        "{entry}"
    );
}

fn verify_beats(case: &str, events: &[Event], trace: &str) {
    // All five streams are checked against the pin and independently against
    // the sequence polynomial, including the first refill after empty.
    let mut counts = [0_usize; 5];
    let mut sum = 0_u32;
    let mut depth = 0;
    let mut stages = ["stage", "read", "push", "pop", "store"].map(|kind| {
        trace.lines().filter_map(move |line| {
            let mut fields = line.split_whitespace();
            (fields.next()? == kind)
                .then(|| u32::from_str_radix(fields.nth(3).unwrap(), 16).unwrap())
        })
    });
    for e in events {
        let index = match (e.who, e.address) {
            ("sub", 0x08_0000..=0x08_003f) => 0,
            ("main", 0x20_0000..=0x20_003f) => 1,
            ("push", _) => {
                depth += 1;
                assert_eq!(e.address, depth);
                2
            }
            ("pop", _) => {
                assert!(depth > 0);
                depth -= 1;
                assert_eq!(e.address, depth);
                3
            }
            ("store", _) => 4,
            _ => continue,
        };
        // The blocked Sub presents word 0 twice across the open grant.
        // Pin both effects separately. Neither can become a second push.
        if index == 0 && case == "blocked" && e.at == 15_151_400 {
            assert_eq!((e.address, e.value), (0x08_0000, 0x8123));
            continue;
        }
        let beat = counts[index];
        assert_eq!(
            stages[index].next(),
            Some(e.value),
            "{case} stage {index} beat {beat}"
        );
        let offset = u32::try_from(beat).unwrap();
        assert_eq!(e.value, 0x8123 + 0x101 * offset);
        if index == 0 {
            assert_eq!(e.address, 0x08_0000 + 2 * offset);
        }
        if index == 1 {
            assert_eq!(e.address, 0x20_0000 + 2 * offset);
        }
        if index == 4 {
            assert_eq!(e.address, 0x0600_2100 + 2 * offset);
            sum = sum.wrapping_mul(3).wrapping_add(e.value);
        }
        counts[index] += 1;
        assert!(counts.windows(2).all(|p| p[0] >= p[1]));
        if index == 3 && beat == 3 {
            assert_eq!((depth, counts[2]), (0, 4));
        }
    }
    assert_eq!(counts, [32; 5]);
    assert!(stages.iter_mut().all(|s| s.next().is_none()));
    assert_eq!(sum, 0x13e7_a550);
}

fn foreign(trace: &str, kind: &str) -> u64 {
    trace
        .lines()
        .find(|l| l.starts_with(kind))
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap()
}

// Normalize cold boots to the command without rounding to the Main grid.
const MAIN_SCALE: i128 = 1_202_454_357_251;

fn reference_interval(trace: &str) -> i128 {
    let accept = i128::from(foreign(trace, "accept")) * 737_869_762_948 + 6;
    let command = i128::from(foreign(trace, "command")) * MAIN_SCALE + 7;
    (accept - command) * 21 * 176
}

fn accept_delta(reference: i128, interval: i128) -> i128 {
    reference - interval * MAIN_SCALE
}

#[test]
fn accept_delta_allows_agreement_and_preserves_sign() {
    // Synthetic local clocks exercise the conversion independently of the
    // external trace files, including their different clock origins.
    let reference = reference_interval("command 1\naccept 2\n");
    assert_eq!(accept_delta(reference, 40_068), -47_169_879_203_024_844);
    assert_eq!(accept_delta(MAIN_SCALE, 1), 0);
    assert_eq!(accept_delta(MAIN_SCALE + 1, 1), 1);
}

fn edge(events: &[Event], who: &str, address: u32) -> u64 {
    events
        .iter()
        .find(|e| e.who == who && e.address == address)
        .unwrap()
        .at
}

fn verify_accept(case: &str, events: &[Event], reference: Option<i128>) {
    let command = i128::from(edge(events, "main", 0xa1_2010));
    let accept = i128::from(edge(events, "sub", 0xff_8010));
    let observed = accept * 567 - command * 176;
    let &(_, recorded) = ACCEPT_INTERVALS.iter().find(|row| row.0 == case).unwrap();
    if let Some(origin) = reference {
        let expected = accept_delta(origin, recorded);
        let delta = accept_delta(origin, observed);
        std::eprintln!("{case} ares minus Play accept delta {delta}");
        assert_eq!(delta, expected, "{case} accept delta");
    } else {
        assert_eq!(observed, recorded, "{case} Play accept interval");
    }
}

fn compare_mailbox(case: &str, trace: &str, polls: &[&Event]) {
    let samples: Vec<_> = trace
        .lines()
        .filter(|l| l.starts_with("poll "))
        .map(|l| u32::from_str_radix(l.split_whitespace().nth(4).unwrap(), 16).unwrap())
        .collect();
    let offset = usize::from(case == "early");
    assert_eq!(polls.len(), samples.len() + offset);
    assert!(polls[..offset].iter().all(|p| p.value == 0));
    assert!(polls[offset..].iter().map(|p| p.value).eq(samples));
    assert_eq!(polls.last().unwrap().value, 0x1234);
    if case == "same" {
        let publication = (u128::from(foreign(trace, "publish")) * 737_869_762_948 - 1) * 21;
        let positive = trace.lines().rfind(|l| l.starts_with("poll ")).unwrap();
        let at = positive
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<u128>()
            .unwrap()
            * 21;
        assert_eq!(publication / (1_202_454_357_251 * 10_260), at / 10_260);
    }
}

fn verify_hold(recorded: &Trace, command: u64, poll: u64) -> usize {
    let &[(dma_start, Some(dma_end))] = recorded.dma_holds.as_slice() else {
        panic!(
            "hold: expected one VDP DMA hold window, got {:?}",
            recorded.dma_holds
        );
    };
    assert!(command < dma_start && dma_start < dma_end && dma_end < poll);
    let before_poll: Vec<_> = recorded
        .events
        .iter()
        .filter(|e| e.who == "offer" && e.at < poll)
        .map(|e| e.at)
        .collect();
    let inside_hold = &recorded.held_offers;
    std::eprintln!(
        "hold: DMA {dma_start}..{dma_end}, {} of {} offers before poll {poll} held at {inside_hold:?}",
        inside_hold.len(),
        before_poll.len(),
    );
    assert!(!inside_hold.is_empty());
    assert!(inside_hold.len() < before_poll.len());
    assert!(inside_hold.iter().all(|at| before_poll.contains(at)));
    before_poll.len()
}

fn compare(case: &str, recorded: &Trace, trace: &str, expected: [u64; 5]) {
    let events = &recorded.events;
    let pick = |who, addr| edge(events, who, addr);
    let command = pick("main", 0xa1_2010);
    let accept = pick("sub", 0xff_8010);
    let publish = pick("sub", 0xff_8020);
    let grant = pick("main", 0xa1_2003);
    assert!(accept * 567 < grant * 176);
    assert_eq!(
        trace.find("dmna ").unwrap() < trace.find("accept ").unwrap(),
        case == "late"
    );
    let polls: Vec<_> = events
        .iter()
        .filter(|e| e.who == "main" && e.address == 0xa1_2020)
        .collect();
    let poll = polls[0].at;
    let seen = polls.last().unwrap().at;
    let pop = pick("pop", 3);
    let done = pick("comm", 0x402a);
    assert_eq!([command, accept, publish, seen, pop], expected);
    assert!(done < command + 100_000);
    compare_mailbox(case, trace, &polls);
    let sync = pick("sync", 0xa1_2020);
    assert_eq!(sync, (poll * 44).div_ceil(567) * 4);
    match case {
        "same" | "control" => {
            assert_eq!(publish * 567 / (176 * 10_260), seen / 10_260);
            let offers = events.iter().filter(|e| e.who == "offer").count();
            assert_eq!(offers, if case == "same" { 120 } else { 93 });
        }
        "line" => assert_eq!(command % 10_260, 0),
        "blocked" => {
            assert!(pick("blocked", 0x08_0000) * 567 < pick("main", 0xa1_2003) * 176);
            let first: Vec<_> = events
                .iter()
                .filter(|e| e.who == "sub" && e.address == 0x08_0000)
                .map(|e| e.at)
                .collect();
            assert_eq!(first, [15_151_400, 15_151_416]);
        }
        "hold" => {
            let before_poll = verify_hold(recorded, command, poll);
            assert!(before_poll > 15);
            assert!(publish * 567 < poll * 176);
        }
        _ => {
            let expiry = events.iter().find(|e| e.who == "timer").unwrap();
            assert_eq!(expiry.value, 3);
            let bias = match case {
                "early" => -4,
                "tie" => 0,
                "late" => 4,
                _ => unreachable!(),
            };
            assert_eq!(i128::from(sync) - i128::from(expiry.at), bias);
            let level = events.iter().find(|e| e.who == "sync").unwrap().value;
            assert_eq!(level, if case == "late" { 3 } else { 0 });
            assert!(pick("sub", 0x08_003e) < sync);
            let ret = events
                .iter()
                .find(|e| e.address == 0xff_8003 && e.value == 1)
                .unwrap();
            assert!(sync < ret.at && ret.at < publish);
            assert!(sync < publish && publish * 567 < seen * 176);
        }
    }
    verify_beats(case, events, trace);
}

#[test]
#[ignore = "build testroms/32xcd and run its ares.py capture"]
fn same_line_differential() {
    // Command (MD), accept and publish (CD oscillator), first positive poll
    // and first DMA pop (MD). Diagnostic cadence stays local to this test.
    for (case, expected) in [
        (
            "same",
            [48_777_120, 15_140_764, 15_144_004, 48_788_040, 48_792_541],
        ),
        (
            "blocked",
            [48_777_120, 15_140_764, 15_154_360, 48_821_472, 48_826_001],
        ),
        (
            "hold",
            [48_777_120, 15_140_764, 15_144_004, 48_845_622, 48_850_165],
        ),
        (
            "line",
            [48_837_600, 15_159_484, 15_162_836, 48_848_520, 48_853_021],
        ),
        (
            "early",
            [48_787_452, 15_144_004, 15_147_404, 48_798_918, 48_803_405],
        ),
        (
            "tie",
            [48_779_346, 15_141_484, 15_144_876, 48_790_812, 48_795_313],
        ),
        (
            "late",
            [48_786_318, 15_143_644, 15_147_036, 48_797_784, 48_802_285],
        ),
        (
            "control",
            [48_777_120, 15_140_764, 15_144_004, 48_788_040, 48_792_709],
        ),
    ] {
        run_case(case, expected);
    }
}

/// One Tower raster line in MD edges (`line` puts its command on a multiple).
const LINE: u64 = 10_260;
/// Fixed cuts of the fixture-only variant: a save point before Main's
/// command at 48,777,120, then equal steps until the disc reports its result.
const FIXED_SAVE: u64 = 4_678 * LINE;
const FIXED_STEP: u64 = 25 * LINE;
const FIXED_LIMIT: u64 = 56_000_000;

// The normal nextest shards already have the pinned 32X SDK. Keep the
// output private to this test and leave the process environment untouched.
fn same_disc() -> Option<super::Power<'static>> {
    use std::{env, path::PathBuf, process::Command};

    let sh = ["doubles/sh-master.bin", "doubles/sh-slave.bin"];
    let disc = "same/pure-disc.bin";
    if env::var_os("TOP_32XCD_FIXTURE_DIR").is_some() {
        return Some(fixture::disc_fixture(disc, sh));
    }
    let sdk = env::var_os("TOP_X32_SDK").map_or_else(
        || {
            PathBuf::from(env::var_os("HOME").unwrap_or_default())
                .join(".local/opt/top-x32-binutils-2.44")
        },
        PathBuf::from,
    );
    if !sdk.join("bin/m68k-elf-as").is_file() || !sdk.join("bin/sh-elf-as").is_file() {
        assert!(env::var_os("CI").is_none(), "missing 32X SDK in CI");
        std::eprintln!(
            "Skipping same_line_fixture_only: no 32X SDK in {}",
            sdk.display()
        );
        return None;
    }
    let out = tempfile::tempdir().unwrap();
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testroms/32xcd/build.sh");
    let status = Command::new("bash")
        .arg(script)
        .arg(out.path())
        .arg("--same-only")
        .env("CROSS", sdk.join("bin/m68k-elf-"))
        .env("SH_CROSS", sdk.join("bin/sh-elf-"))
        .status()
        .unwrap();
    assert!(status.success(), "assemble the 32X CD fixtures");
    Some(fixture::disc_fixture_in(out.path(), disc, sh))
}

#[test]
fn same_line_fixture_only() {
    let Some(mut power) = same_disc() else { return };
    power.profile = Profile::Play;
    let mut system = build(power).unwrap();
    let mut recovery = system.slot();
    let mut before = system.slot();
    let mut hash = system.hash_tools();
    let totals = core::array::from_fn(|_| Cell::new(0));
    let save = Time::md(FIXED_SAVE);
    assert_eq!(
        system.run_until(&mut ProfiledPlay(Work(&totals)), save, &mut recovery),
        RunOutcome::Reached(save)
    );
    assert_ne!(&system.machine.sys.md.work_ram()[..4], b"PASS");
    system.save(&mut before).unwrap();
    let guard = TraceGuard::start();
    let mut cuts = Vec::new();
    let mut edge = FIXED_SAVE;
    while &system.machine.sys.md.work_ram()[..4] != b"PASS" {
        edge += FIXED_STEP;
        assert!(edge < FIXED_LIMIT, "no result by the last fixed cut");
        let at = Time::md(edge);
        assert_eq!(
            system.run_until(&mut ProfiledPlay(Work(&totals)), at, &mut recovery),
            RunOutcome::Reached(at)
        );
        assert_ne!(&system.machine.sys.md.work_ram()[..4], b"FAIL");
        cuts.push(at);
    }
    verify_accept("same", &guard.take().events, None);
    fixture::verify_handoff(&system.machine.sys);
    verify_work("fixture-only", &totals, system.sh_retirements());

    // The same cuts with the hooks off reach the same state.
    let expected_hash = system.state_hash(&mut hash.0, &mut hash.1).unwrap();
    system.load(&mut before).unwrap();
    for at in cuts {
        assert_eq!(
            system.run_until(&mut Play, at, &mut recovery),
            RunOutcome::Reached(at)
        );
    }
    assert_eq!(
        system.state_hash(&mut hash.0, &mut hash.1).unwrap(),
        expected_hash
    );
}

fn run_case(case: &str, expected: [u64; 5]) {
    let disc = if case == "control" { "same" } else { case };
    let trace = oracle(disc);
    let mut power = fixture::disc_fixture(
        &alloc::format!("{disc}/pure-disc.bin"),
        ["doubles/sh-master.bin", "doubles/sh-slave.bin"],
    );
    power.profile = Profile::Play;
    let mut system = build(power).unwrap();
    if case == "control" {
        system.machine.sys.config.service = MainService::CARTRIDGE;
    }
    let mut recovery = system.slot();
    let mut before = system.slot();
    let mut hash = system.hash_tools();
    let totals = core::array::from_fn(|_| Cell::new(0));
    let mut guard = Some(TraceGuard::start());
    let mut last_cut = 0;
    // Use the reference's actual raster cuts, including both partial cuts.
    for line in trace.lines().filter(|l| l.starts_with("cut ")).skip(1) {
        let mut fields = line.split_whitespace().skip(1);
        let field = fields.next().unwrap().parse::<u64>().unwrap();
        let at = Time::md(fields.next().unwrap().parse::<u64>().unwrap() * 3);
        last_cut = field;
        if field == 20 {
            system.save(&mut before).unwrap();
        }
        assert_eq!(
            system.run_until(&mut ProfiledPlay(Work(&totals)), at, &mut recovery),
            RunOutcome::Reached(at)
        );
        let machine = &system.machine.sys;
        let main = &machine.md.work_ram()[..4];
        assert_ne!(main, b"FAIL");
        assert_eq!(main == b"PASS", field >= 20, "{case} cut {field}");
        if field == 20 {
            let recorded = guard.take().unwrap().take();
            verify_accept(case, &recorded.events, Some(reference_interval(&trace)));
            compare(case, &recorded, &trace, expected);
            verify_order(case, &recorded.events);
            fixture::verify_handoff(machine);
            assert_eq!(
                &machine.slot.island.cd_comm()[12..14],
                &0x8123_u16.to_be_bytes()
            );
            verify_work(case, &totals, system.sh_retirements());
            let expected_hash = system.state_hash(&mut hash.0, &mut hash.1).unwrap();
            system.load(&mut before).unwrap();
            assert_eq!(
                system.run_until(&mut Play, at, &mut recovery),
                RunOutcome::Reached(at)
            );
            assert_eq!(
                system.state_hash(&mut hash.0, &mut hash.1).unwrap(),
                expected_hash
            );
        }
    }
    assert_eq!(last_cut, 24);
}

/// Run the cartridge qualification programs on the combined board with
/// the same synthetic CD inputs in either schedule.
pub(crate) fn adapter_machine(
    boot: crate::mcd::Boot,
    profile: Profile,
    firmware: crate::S32xFirmware,
) -> crate::System<super::S32xCd> {
    let mut p = super::tests::power(boot, profile);
    p.firmware.adapter = firmware;
    build(p).unwrap()
}

fn synthetic_play_machine(main: &[u8]) -> crate::System<super::S32xCd> {
    let mut p = super::tests::power(super::Boot::Disc, Profile::Play);
    for rom in [
        p.firmware.adapter.master.as_mut_slice(),
        p.firmware.adapter.slave.as_mut_slice(),
    ] {
        for (i, word) in [0x10_u32, 0x0603_f000, 0x40, 0x0603_f000]
            .iter()
            .enumerate()
        {
            rom[4 * i..4 * i + 4].copy_from_slice(&word.to_be_bytes());
        }
        rom[0x10..0x14].copy_from_slice(&[0xaf, 0xfe, 0x00, 0x09]);
        rom[0x40..0x44].copy_from_slice(&[0xaf, 0xfe, 0x00, 0x09]);
    }
    let mut system = build(p).unwrap();
    system
        .machine
        .sys
        .md
        .seed_writer(&[0, 0xff, 0xff, 0xfc, 0, 0xff, 0x10, 0], main);
    system
}

fn push_write_word(program: &mut Vec<u8>, addr: u32, data: u16) {
    program.extend([0x33, 0xfc]);
    program.extend(data.to_be_bytes());
    program.extend(addr.to_be_bytes());
}

#[test]
fn hold_trace_separates_offers_inside_dma_hold() {
    let mut main = Vec::new();
    push_write_word(&mut main, 0xa1_5100, 3);
    push_write_word(&mut main, 0xa1_2010, 0x1234);
    for control in [
        0x8114_u16, 0x8f02, 0x9300, 0x9402, 0x9500, 0x9600, 0x977f, 0x4000, 0x0080,
    ] {
        push_write_word(&mut main, 0xc0_0004, control);
    }
    // MOVE.W 0xa12020,D0 (first poll after the DMA hold); BRA .; NOP
    main.extend([0x30, 0x39, 0x00, 0xa1, 0x20, 0x20, 0x60, 0xfe, 0x4e, 0x71]);
    let mut system = synthetic_play_machine(&main);
    let mut recovery = system.slot();
    let guard = TraceGuard::start();
    let target = Time::md(10 * LINE);
    assert_eq!(
        system.run_until(&mut Play, target, &mut recovery),
        RunOutcome::Reached(target)
    );
    let recorded = guard.take();
    let command = edge(&recorded.events, "main", 0xa1_2010);
    let poll = edge(&recorded.events, "main", 0xa1_2020);
    let before_poll = verify_hold(&recorded, command, poll);
    assert!(before_poll > 15);
}

#[test]
fn profiled_sh_work_excludes_turns_rolled_back_by_recovery_rewind() {
    let mut main = Vec::new();
    push_write_word(&mut main, 0xa1_5100, 3);
    main.extend([0x30, 0x3c, 0x01, 0x2c]); // MOVE.W #300,D0
    main.extend([0x4e, 0x71, 0x51, 0xc8, 0xff, 0xfc]); // NOP; DBRA D0,-4
    // VDP debug selector 1 + write triggers a RenderError::DebugWrite device stop.
    push_write_word(&mut main, 0xc0_0018, 0x0100);
    push_write_word(&mut main, 0xc0_001c, 0x0001);
    main.extend([0x60, 0xfe, 0x4e, 0x71]); // BRA .; NOP
    let mut system = synthetic_play_machine(&main);
    let mut recovery = system.slot();
    let mut before = system.slot();
    let start = Time::md(LINE);
    assert_eq!(
        system.run_until(&mut Play, start, &mut recovery),
        RunOutcome::Reached(start)
    );
    system.save(&mut before).unwrap();

    let target = Time::md(20 * LINE);
    let sh_before = system.sh_retirements();
    let rewound_totals = core::array::from_fn(|_| Cell::new(0));
    let cut = match system.run_until(
        &mut ProfiledPlay(Work(&rewound_totals)),
        target,
        &mut recovery,
    ) {
        RunOutcome::DeviceStopped { cut, .. } => cut,
        other => panic!("expected VDP device stop, got {other:?}"),
    };
    assert!(cut.edge > start.edge && cut.edge < target.edge);
    let sh_after_rewind = system.sh_retirements();
    let rewound_sh = [Stage::ShMaster, Stage::ShSlave].map(|s| rewound_totals[s as usize].get());

    system.load(&mut before).unwrap();
    let clean_before = system.sh_retirements();
    let clean_totals = core::array::from_fn(|_| Cell::new(0));
    assert_eq!(
        system.run_until(&mut ProfiledPlay(Work(&clean_totals)), cut, &mut recovery),
        RunOutcome::Reached(cut)
    );
    let clean_after = system.sh_retirements();
    let clean_sh = [Stage::ShMaster, Stage::ShSlave].map(|s| clean_totals[s as usize].get());

    assert!(clean_sh[0] > 0 && clean_sh[1] > 0);
    assert_eq!(
        clean_sh,
        [
            clean_after[0].wrapping_sub(clean_before[0]),
            clean_after[1].wrapping_sub(clean_before[1]),
        ]
    );
    assert_eq!(rewound_sh, clean_sh);
    for (i, ((after, before), reported)) in sh_after_rewind
        .into_iter()
        .zip(sh_before)
        .zip(rewound_sh)
        .enumerate()
    {
        assert!(
            after.wrapping_sub(before) > reported,
            "chip {i} should have rolled back and replayed turns"
        );
    }
}
