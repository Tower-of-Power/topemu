// SPDX-License-Identifier: MPL-2.0
//! Synthetic 68000 programs on Neo Geo machines whose cartridges share one link
//! cable on the ADR-0040 bench (I-NG-LINK2, #1065).
//!
//! The programs follow the transaction that S-NG-MVS quirk 25 records from the
//! games: remember status bit 3, write a command byte, wait for the bit to flip,
//! read the answer. No game, BIOS or microcontroller image is used.

use std::num::NonZeroU64;

use top_core::{
    Play, RunOutcome, System,
    neogeo::{Board, Cartridge, Firmware, LinkProfile, NeoGeo, NeoGeoExt, comm},
};
use top_host_api::{EventError, HostEvent, HostEventKind, ResetKind, StateError, Time, VideoOut};
use top_runtime::bench::{NEOGEO_LINK, NeoGeoLinkSeat, neogeo_link_cable};
use top_workbench::{
    Bench, BenchFile, BenchHost, CableError, HostSample, InputRouter, Instant, Levels,
    PowerOnError, Schedule, Seat, SeatClock, SeatFault, SeatImage, SeatIndex, SeatOutputs,
    SeatSink, TurnBound, TurnEnd, TurnOutcome,
};

const LEFT: SeatIndex = SeatIndex(0);
const RIGHT: SeatIndex = SeatIndex(1);

const RIDING_HERO: u16 = 0x0006;
const LEAGUE_BOWLING: u16 = 0x0019;
const THRASH_RALLY: u16 = 0x0038;

const ORIGIN: u32 = 0x200;
const STATUS: u32 = 0x20_0000;
const DATA: u32 = 0x20_0001;
const WATCHDOG: u32 = 0x30_0001;

/// Offsets in work RAM (`$100000`) where the programs leave their results.
const FIRST: usize = 0x1000;
const FLAGS: usize = 0x100e;
const SECOND: usize = 0x1010;
const DONE: usize = 0x1020;

const HELLO: [u8; 13] = *b"hello, cabin!";
const REPLY: [u8; 13] = *b"reply from B.";
const CLOSE: [u8; 13] = *b"closing line.";

/// Turns in which the exchange ends with room to spare: about 117,000 cycles of
/// the microcontroller, 8,192 per turn.
const TURNS: usize = 18;

/// A payload as the 68000 gets it back: the bytes, then their check.
fn checked(data: [u8; 13]) -> Vec<u8> {
    data.into_iter().chain([!data[12]]).collect()
}

fn halves(value: u32) -> [u16; 2] {
    let [a, b, c, d] = value.to_be_bytes();
    [u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d])]
}

fn ram(offset: usize) -> u32 {
    0x10_0000 + u32::try_from(offset).unwrap()
}

/// A few 68000 instructions, placed at [`ORIGIN`].
#[derive(Clone, Default)]
struct Program(Vec<u16>);

impl Program {
    /// The `talk` subroutine, then the entry point after it: send D1, wait for the
    /// completion signal and return the answer in D1.
    fn new() -> (Self, u32) {
        let mut p = Self::default();
        p.op_address(0x1439, STATUS); // MOVE.B status,D2
        p.0.extend([0x0202, 0x0008]); // ANDI.B #8,D2
        p.op_address(0x13c1, DATA); // MOVE.B D1,data
        let wait = p.0.len();
        p.op_address(0x13c0, WATCHDOG); // MOVE.B D0,watchdog
        p.op_address(0x1639, STATUS); // MOVE.B status,D3
        p.0.extend([0x0203, 0x0008]); // ANDI.B #8,D3
        p.0.push(0xb602); // CMP.B D2,D3
        p.branch(0x6700, wait); // BEQ wait
        p.op_address(0x1239, DATA); // MOVE.B data,D1
        p.0.push(0x4e75); // RTS
        let entry = ORIGIN + 2 * u32::try_from(p.0.len()).unwrap();
        (p, entry)
    }

    fn op_address(&mut self, op: u16, address: u32) {
        self.0.push(op);
        self.0.extend(halves(address));
    }

    /// A branch with a word displacement back to word `to`.
    fn branch(&mut self, op: u16, to: usize) {
        self.0.push(op);
        let back = u16::try_from(2 * (self.0.len() - to)).unwrap();
        self.0.push(back.wrapping_neg());
    }

    /// Pass the time that the microcontroller needs to start: 10 clocks a step.
    fn delay(&mut self, steps: u16) {
        self.0.extend([0x303c, steps - 1]); // MOVE.W #steps-1,D0
        self.0.extend([0x51c8, 0xfffe]); // DBRA D0,*
    }

    fn say(&mut self, byte: u8) {
        self.0.extend([0x123c, u16::from(byte)]); // MOVE.B #byte,D1
        self.op_address(0x4eb9, ORIGIN); // JSR talk
    }

    /// `LEA offset(work RAM),A0`
    fn store_at(&mut self, offset: usize) {
        self.op_address(0x41f9, ram(offset));
    }

    fn say_and_store(&mut self, byte: u8) {
        self.say(byte);
        self.0.push(0x10c1); // MOVE.B D1,(A0)+
    }

    /// `MOVE.B source,destination`
    fn copy(&mut self, source: u32, destination: u32) {
        self.op_address(0x13f9, source);
        self.0.extend(halves(destination));
    }

    /// Ask for the members heard until `member` is among them.
    fn wait_for(&mut self, member: u8) {
        let again = self.0.len();
        self.say(0x70);
        self.0.extend([0x0801, u16::from(member)]); // BTST #member,D1
        self.branch(0x6700, again); // BEQ again
    }

    /// Send `data` and keep what comes back, the buffer of `peer`.
    fn exchange(&mut self, peer: u8, data: [u8; 13]) {
        self.say(0xc0 | peer);
        self.store_at(FIRST);
        for byte in checked(data) {
            self.say_and_store(byte);
        }
        self.copy(STATUS, ram(FLAGS));
    }

    /// Read the buffer of `peer` until it starts with `first`.
    fn read_until(&mut self, peer: u8, first: u8) {
        let again = self.0.len();
        self.say(0x50 | peer);
        self.say(0x4d);
        self.store_at(SECOND);
        for _ in 0..14 {
            self.say_and_store(0);
        }
        self.0.extend([0x0c39, u16::from(first)]); // CMPI.B #first,SECOND
        self.0.extend(halves(ram(SECOND)));
        self.branch(0x6600, again); // BNE again
    }

    /// Mark the end and keep the watchdog quiet.
    fn finish(&mut self) {
        self.0.extend([0x13fc, 0x00a5]); // MOVE.B #$A5,DONE
        self.0.extend(halves(ram(DONE)));
        let idle = self.0.len();
        self.op_address(0x13c0, WATCHDOG);
        self.branch(0x6000, idle);
    }
}

/// Member 0 speaks first and gets the reply with its second packet.
fn caller(delay: u16) -> (Program, u32) {
    let (mut p, entry) = Program::new();
    p.delay(delay);
    p.say(0x10);
    p.say(0xad);
    for byte in checked(HELLO) {
        p.say(byte);
    }
    p.wait_for(1);
    p.exchange(1, CLOSE);
    p.finish();
    (p, entry)
}

/// Member 1 waits for member 0, replies, and waits for the second packet.
fn answerer(delay: u16) -> (Program, u32) {
    let (mut p, entry) = Program::new();
    p.delay(delay);
    p.say(0x11);
    p.wait_for(0);
    p.exchange(0, REPLY);
    p.read_until(0, CLOSE[0]);
    p.finish();
    (p, entry)
}

fn put_words(out: &mut [u8], at: usize, code: &[u16]) {
    for (place, word) in out[at..].chunks_exact_mut(2).zip(code) {
        place.copy_from_slice(&word.to_be_bytes());
    }
}

/// A machine whose BIOS selects the cartridge vectors and jumps to `entry`.
fn system(board: Board, ngh: u16, (code, entry): &(Program, u32)) -> System<NeoGeo> {
    let mut z80 = vec![0; 0x1_0000];
    z80[..3].copy_from_slice(&[0x76, 0x18, 0xfd]); // HALT; JR -3
    let mut bios = vec![0; 0x2_0000];
    put_words(&mut bios, 0, &[0x0010, 0xf300, 0x00c0, 0x0100]);
    let [hi, lo] = halves(*entry);
    put_words(
        &mut bios,
        0x100,
        &[0x13fc, 0x0000, 0x003a, 0x0013, 0x4ef9, hi, lo],
    );
    let pair = board.has_system_pair();
    let firmware = Firmware::new(
        board,
        bios.into(),
        pair.then(|| z80.clone().into()),
        pair.then(|| vec![0; 0x2_0000].into()),
        vec![0; 0x1_0000].into(),
    )
    .unwrap();
    let mut p = vec![0; 0x20_0000];
    p[0x100..0x107].copy_from_slice(b"NEO-GEO");
    p[0x108..0x10a].copy_from_slice(&ngh.to_be_bytes());
    put_words(&mut p, usize::try_from(ORIGIN).unwrap(), &code.0);
    let cartridge = Cartridge {
        link: LinkProfile::from_program(&p),
        p: p.into(),
        m1: z80.into(),
        ..Cartridge::default()
    };
    System::neogeo_boot(board, firmware, Some(cartridge), NonZeroU64::MIN).unwrap()
}

fn seat(board: Board, ngh: u16, program: &(Program, u32)) -> NeoGeoLinkSeat {
    NeoGeoLinkSeat::new(system(board, ngh, program)).unwrap()
}

/// The two cabinets of the exchange. They do not start in step.
fn pair(board: Board, ngh: u16, schedule: Schedule) -> Bench<NeoGeoLinkSeat> {
    let mut bench = Bench::power_on_with(
        vec![
            (seat(board, ngh, &caller(8_000)), 0),
            (seat(board, ngh, &answerer(9_100)), 0),
        ],
        vec![neogeo_link_cable(board, &[LEFT, RIGHT])],
        InputRouter::default(),
    )
    .unwrap();
    bench.set_schedule(schedule);
    bench
}

#[derive(Default)]
struct Host {
    rollbacks: usize,
}

impl SeatSink for Host {
    fn outputs(&mut self) -> SeatOutputs<'_> {
        panic!("no host output on the link bench")
    }

    fn video(&mut self, _: VideoOut<'_>) {
        panic!("no display on the link bench")
    }

    fn mark(&mut self) {}

    fn take_back(&mut self) {
        self.rollbacks += 1;
    }
}

impl BenchHost for Host {
    fn sample(&mut self, _: Instant, _: &[SeatIndex]) -> HostSample {
        HostSample {
            pads: Vec::new(),
            direct: Vec::new(),
        }
    }

    fn sink(&mut self, _: SeatIndex) -> &mut dyn SeatSink {
        self
    }
}

fn turns(bench: &mut Bench<NeoGeoLinkSeat>, count: usize) -> Host {
    let mut host = Host::default();
    for _ in 0..count {
        assert_eq!(bench.step(&mut host).unwrap().end, TurnEnd::Complete);
    }
    host
}

/// Ticks of one E cycle of the microcontroller.
fn cycle(board: Board) -> u64 {
    board.grid().master() * comm::MASTER_PER_CYCLE
}

fn at(board: Board, edge: u64) -> Time {
    Time {
        domain: board.domain(),
        edge,
    }
}

/// Run a lone machine and return what it put on the cable.
fn until(console: &mut NeoGeoLinkSeat, target: Time) -> Vec<(Time, u64)> {
    assert_eq!(
        console.turn(TurnBound::Until(target), &mut Host::default()),
        TurnOutcome::Reached
    );
    assert_eq!(console.cut(), target);
    let mut changes = Vec::new();
    console
        .link_end(NEOGEO_LINK)
        .unwrap()
        .take_drives(&mut changes);
    changes
}

fn deliver(console: &mut NeoGeoLinkSeat, at: Time, value: u64) {
    console.link_end(NEOGEO_LINK).unwrap().deliver(at, value);
}

fn work(console: &NeoGeoLinkSeat) -> &[u8] {
    console.machine().work_ram()
}

#[track_caller]
fn same(a: &[u8], b: &[u8]) {
    assert_eq!(a.len(), b.len());
    assert_eq!(a.iter().zip(b).position(|(x, y)| x != y), None);
}

#[track_caller]
fn assert_exchanged(bench: &Bench<NeoGeoLinkSeat>) {
    let [left, right] = [LEFT, RIGHT].map(|index| work(bench.seat(index).unwrap()));
    assert_eq!((left[DONE], right[DONE]), (0xa5, 0xa5), "both ended");
    assert_eq!(left[FIRST..FIRST + 14], checked(REPLY));
    assert_eq!(right[FIRST..FIRST + 14], checked(HELLO));
    assert_eq!(right[SECOND..SECOND + 14], checked(CLOSE));
    // Nothing refused, the check accepted and no framing error.
    assert_eq!((left[FLAGS] & 7, right[FLAGS] & 7), (7, 7));
}

/// Negotiation and packets both ways, on both boards and with the header of both
/// titles. The program is synthetic: it says nothing about the titles' own
/// start-up and set-up exchanges.
#[test]
fn neogeo_link_handshake_and_packets_go_both_ways() {
    for (board, ngh) in [(Board::Mvs, RIDING_HERO), (Board::Aes, LEAGUE_BOWLING)] {
        let mut bench = pair(board, ngh, Schedule::Speculative);
        turns(&mut bench, TURNS);
        assert_exchanged(&bench);
    }
}

/// The schedule changes neither machine at any cut of a whole exchange, and two
/// runs are the same run.
#[test]
fn neogeo_link_lockstep_and_speculative_schedules_agree() {
    let schedules = [
        Schedule::Lockstep,
        Schedule::Speculative,
        Schedule::Speculative,
    ];
    let mut benches = schedules.map(|schedule| pair(Board::Mvs, RIDING_HERO, schedule));
    let mut rollbacks = [0; 3];
    for _ in 0..TURNS {
        let mut files = Vec::new();
        for (bench, count) in benches.iter_mut().zip(&mut rollbacks) {
            *count += turns(bench, 1).rollbacks;
            files.push(bench.save().unwrap().encode());
        }
        same(&files[0], &files[1]);
        same(&files[1], &files[2]);
    }
    assert_eq!(rollbacks[0], 0);
    assert!(rollbacks[1] > 0);
    assert_eq!(rollbacks[1], rollbacks[2]);
    benches.iter().for_each(assert_exchanged);
}

/// Bench files taken while packets are on the wire resume to the same end.
#[test]
fn neogeo_link_bench_files_resume_inside_a_packet() {
    let mut bench = pair(Board::Mvs, RIDING_HERO, Schedule::Speculative);
    let mut files: Vec<(usize, Vec<u8>)> = Vec::new();
    for turn in 0..TURNS {
        // A packet crosses about four turns, so this takes one file of each.
        let sending = [LEFT, RIGHT]
            .iter()
            .any(|&index| bench.seat(index).unwrap().machine().comm().sending());
        if sending && files.last().is_none_or(|&(last, _)| last + 4 <= turn) {
            files.push((turn, bench.save().unwrap().encode()));
        }
        turns(&mut bench, 1);
    }
    assert!(files.len() > 1, "packets were cut by turns");
    assert_exchanged(&bench);
    let end = bench.save().unwrap().encode();
    for (turn, file) in &files {
        let mut resumed = pair(Board::Mvs, RIDING_HERO, Schedule::Speculative);
        resumed.load(&BenchFile::decode(file).unwrap()).unwrap();
        turns(&mut resumed, TURNS - turn);
        same(&resumed.save().unwrap().encode(), &end);
    }
}

/// Cuts anywhere, with a restore on the way, give the uncut run.
#[test]
fn neogeo_link_cuts_do_not_change_a_machine() {
    let board = Board::Mvs;
    let tick = cycle(board);
    let end = at(board, 45_000 * tick);
    let start = || {
        let mut console = seat(board, RIDING_HERO, &caller(4_000));
        deliver(&mut console, at(board, 9_000 * tick), 0);
        deliver(&mut console, at(board, 9_040 * tick), 1);
        console
    };
    let mut whole = start();
    let expected = until(&mut whole, end);
    assert!(expected.len() > 10, "a packet is under way");
    assert!(expected.is_sorted_by_key(|&(at, _)| at.edge));
    assert!(expected.iter().all(|&(at, _)| at.edge % tick == 0));

    let mut split = start();
    let mut drives = Vec::new();
    for edge in [1, tick - 1, tick, tick + 1] {
        drives.extend(until(&mut split, at(board, edge)));
    }
    let mut restored = false;
    while split.cut() != end {
        let next = (split.cut().edge + 97 * tick + 7).min(end.edge);
        drives.extend(until(&mut split, at(board, next)));
        // The last arrival is past, so the connector has nothing to lose.
        if !restored && next > 32_000 * tick && split.machine().comm().transmitting() {
            let image = split.checkpoint().unwrap();
            let digest = split.digest().unwrap();
            until(&mut split, at(board, next + 100 * tick));
            split.restore(&image).unwrap();
            assert_eq!(split.digest().unwrap(), digest);
            restored = true;
        }
    }
    assert!(restored);
    assert_eq!(drives, expected);
    assert_eq!(split.digest().unwrap(), whole.digest().unwrap());
    same(
        &split.checkpoint().unwrap().0,
        &whole.checkpoint().unwrap().0,
    );
}

/// A damaged or foreign checkpoint changes nothing.
#[test]
fn neogeo_link_checkpoints_refuse_damage_and_other_machines() {
    let board = Board::Mvs;
    let mut console = seat(board, RIDING_HERO, &caller(4_000));
    until(&mut console, at(board, 12_000 * cycle(board)));
    let image = console.checkpoint().unwrap();
    let digest = console.digest().unwrap();
    for place in [0, 8, 40, image.0.len() / 2, image.0.len() - 1] {
        let mut damaged = image.clone();
        damaged.0[place] ^= 1;
        assert_eq!(console.restore(&damaged), Err(StateError::Invalid));
    }
    for length in [0, 7, 30, image.0.len() - 1] {
        let short = SeatImage(image.0[..length].to_vec());
        assert_eq!(console.restore(&short), Err(StateError::Invalid));
    }
    let mut other = seat(board, LEAGUE_BOWLING, &caller(4_000));
    assert_eq!(other.restore(&image), Err(StateError::Incompatible));
    assert_ne!(other.identity(), console.identity());
    assert_eq!(console.digest().unwrap(), digest);
}

/// A soft reset releases the wire and starts the microcontroller again.
#[test]
fn neogeo_link_reset_releases_the_wire() {
    let board = Board::Mvs;
    let tick = cycle(board);
    let mut console = seat(board, RIDING_HERO, &caller(4_000));
    while console.machine().comm().level() {
        let next = console.cut().edge + 8 * tick;
        assert!(next < 80_000 * tick, "the machine never spoke");
        until(&mut console, at(board, next));
    }
    let cut = console.cut();
    console
        .admit(&[HostEvent {
            at: None,
            kind: HostEventKind::Reset(ResetKind::Soft),
        }])
        .unwrap();
    assert!(until(&mut console, cut).is_empty());
    let after = until(&mut console, at(board, cut.edge + 1_000 * tick));
    assert_eq!(after, [(cut, 1)]);
    assert_eq!(console.machine().comm().status(), 15);
    assert_eq!(console.machine().comm().answer(), 0xff);
}

/// A release that the cable has not taken yet survives the reset.
#[test]
fn neogeo_link_reset_does_not_leave_the_cable_low() {
    let board = Board::Mvs;
    let tick = cycle(board);
    let mut console = seat(board, RIDING_HERO, &caller(4_000));
    while console.machine().comm().level() {
        let next = console.cut().edge + 8 * tick;
        assert!(next < 80_000 * tick, "the machine never spoke");
        until(&mut console, at(board, next));
    }
    while !console.machine().comm().level() {
        let next = at(board, console.cut().edge + 8 * tick);
        let outcome = console.turn(TurnBound::Until(next), &mut Host::default());
        assert_eq!(outcome, TurnOutcome::Reached);
    }
    let cut = console.cut();
    console
        .admit(&[HostEvent {
            at: None,
            kind: HostEventKind::Reset(ResetKind::Soft),
        }])
        .unwrap();
    let after = until(&mut console, at(board, cut.edge + 1_000 * tick));
    assert_eq!(after, [(cut, 1)]);
}

/// Each player's buttons reach the program and stay when the other's change.
#[test]
fn neogeo_link_pads_reach_the_machine() {
    let board = Board::Mvs;
    let mut sampler = Program::default();
    sampler.copy(0x30_0000, ram(FIRST));
    sampler.copy(0x34_0000, ram(FIRST + 1));
    sampler.copy(0x38_0000, ram(FIRST + 2));
    sampler.op_address(0x13c0, WATCHDOG);
    sampler.branch(0x6000, 0);
    let sampler = (sampler, ORIGIN);
    let mut console = seat(board, RIDING_HERO, &sampler);
    let pad = |port, buttons| HostEvent {
        at: None,
        kind: HostEventKind::Pad { port, buttons },
    };
    let read = |console: &mut NeoGeoLinkSeat| {
        let next = console.cut().edge + 1_000 * cycle(board);
        until(console, at(board, next));
        let bytes = work(console);
        [bytes[FIRST], bytes[FIRST + 1], bytes[FIRST + 2] & 15]
    };
    assert_eq!(read(&mut console), [0xff, 0xff, 0x0f]);
    // RetroPad: 3 Start, 2 Select, 4 Up, 8 A.
    console.admit(&[pad(0, 1 << 3 | 1 << 4)]).unwrap();
    console.admit(&[pad(1, 1 << 2 | 1 << 8)]).unwrap();
    assert_eq!(read(&mut console), [0xfe, 0xef, 0b0110]);
    let image = console.checkpoint().unwrap();
    console.release_port(0).unwrap();
    assert_eq!(read(&mut console), [0xff, 0xef, 0b0111]);
    // What the other player holds is part of the checkpoint.
    let mut fresh = seat(board, RIDING_HERO, &sampler);
    fresh.restore(&image).unwrap();
    fresh.release_port(1).unwrap();
    assert_eq!(read(&mut fresh), [0xfe, 0xff, 0b1110]);

    assert_eq!(console.release_port(2), Err(EventError::Unsupported));
    assert_eq!(
        console.admit(&[pad(0, 0), pad(1, 0)]),
        Err(EventError::Unsupported)
    );
}

/// A pad event is two changes in the machine's queue of 32. With room for only one
/// of them the seat refuses the event whole.
#[test]
fn neogeo_link_refused_pads_change_nothing() {
    let mut console = seat(Board::Mvs, RIDING_HERO, &caller(4_000));
    let pad = |buttons| HostEvent {
        at: None,
        kind: HostEventKind::Pad { port: 0, buttons },
    };
    for _ in 0..15 {
        console.admit(&[pad(1 << 4)]).unwrap();
    }
    console
        .admit(&[HostEvent {
            at: None,
            kind: HostEventKind::Reset(ResetKind::Soft),
        }])
        .unwrap();
    let before = console.checkpoint().unwrap();
    assert_eq!(console.admit(&[pad(1 << 3)]), Err(EventError::Refused));
    same(&console.checkpoint().unwrap().0, &before.0);
}

/// One bus: an end hears every other end, and low wins.
#[test]
fn neogeo_link_cable_is_one_shared_wire() {
    let ends = [SeatIndex(0), SeatIndex(1), SeatIndex(2)];
    let mut cable = neogeo_link_cable(Board::Mvs, &ends).cable;
    let mut settle = |driven: &[(u8, u64)]| {
        let mut out = Levels::new();
        cable.settle(0, driven, &mut out);
        out
    };
    assert_eq!(settle(&[(0, 0)]), [(1, 0), (2, 0)]);
    assert_eq!(settle(&[(1, 0)]), [(0, 0)]);
    assert_eq!(settle(&[(0, 1)]), [(1, 1)]);
    assert_eq!(settle(&[(0, 0), (1, 1)]), [(0, 1), (1, 0)]);
    assert_eq!(cable.save(), [1]);
    for bad in [&[][..], &[8], &[0, 0]] {
        assert_eq!(cable.restore(bad), Err(StateError::Invalid));
    }
    assert_eq!(cable.save(), [1]);
}

#[test]
fn neogeo_link_refuses_what_it_cannot_carry() {
    let idle = || {
        let mut p = Program::default();
        p.finish();
        (p, ORIGIN)
    };
    // Thrash Rally's microcontroller is another part (U-2429).
    for ngh in [THRASH_RALLY, 0x0001] {
        let other = NeoGeoLinkSeat::new(system(Board::Mvs, ngh, &idle()));
        assert_eq!(other.err(), Some(EventError::Refused));
    }
    let mut late = system(Board::Mvs, RIDING_HERO, &idle());
    let mut recovery = late.slot();
    let outcome = late.run_until(&mut Play, at(Board::Mvs, 10_000), &mut recovery);
    assert!(matches!(outcome, RunOutcome::Reached(_)));
    assert_eq!(NeoGeoLinkSeat::new(late).err(), Some(EventError::Refused));

    let clock = |console: &NeoGeoLinkSeat| SeatClock::new(console.rate(), console.cut(), 0);
    let mvs = clock(&seat(Board::Mvs, RIDING_HERO, &idle())).unwrap();
    let aes = clock(&seat(Board::Aes, RIDING_HERO, &idle())).unwrap();
    let cable = |ends: u8| {
        let seats: Vec<_> = (0..ends).map(SeatIndex).collect();
        neogeo_link_cable(Board::Mvs, &seats).cable
    };
    for ends in 0..6 {
        let clocks = vec![mvs; usize::from(ends)];
        assert_eq!(cable(ends).accepts(&clocks), (2..=4).contains(&ends));
    }
    assert!(!cable(2).accepts(&[aes, aes]));
    assert!(!cable(2).accepts(&[mvs]));
    for ends in 2..=3 {
        let seats: Vec<_> = (0..ends).map(SeatIndex).collect();
        let chain = neogeo_link_cable(Board::Aes, &seats).cable;
        assert_eq!(chain.accepts(&vec![aes; seats.len()]), ends == 2);
    }
    let mixed = Bench::power_on_with(
        vec![
            (seat(Board::Mvs, RIDING_HERO, &idle()), 0),
            (seat(Board::Aes, RIDING_HERO, &idle()), 0),
        ],
        vec![neogeo_link_cable(Board::Mvs, &[LEFT, RIGHT])],
        InputRouter::default(),
    );
    assert!(matches!(
        mixed,
        Err(PowerOnError::Cable(0, CableError::UnequalClocks))
    ));

    let mut console = seat(Board::Mvs, RIDING_HERO, &idle());
    until(&mut console, at(Board::Mvs, 5_000));
    let mut turn = |bound| console.turn(bound, &mut Host::default());
    assert_eq!(
        turn(TurnBound::Field),
        TurnOutcome::Failed(SeatFault::Contract)
    );
    for bad in [at(Board::Mvs, 4_999), at(Board::Aes, 6_000)] {
        assert_eq!(
            turn(TurnBound::Until(bad)),
            TurnOutcome::Failed(SeatFault::BadCut)
        );
    }
    deliver(&mut console, at(Board::Mvs, 5_000), 2);
    assert_eq!(
        console.turn(
            TurnBound::Until(at(Board::Mvs, 6_000)),
            &mut Host::default()
        ),
        TurnOutcome::Failed(SeatFault::Contract)
    );
}
