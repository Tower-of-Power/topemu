// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 HALT and slow-cycle witnesses for the SALLY bus contract:
//! the top-6502 per-access clock section and ADR-0038 "Board events and ties".
//!
//! The test board owns the schedule in ADR-0038 reference ticks. Its decode is
//! only a stand-in for the board's: low TIA addresses and `$0280-$02FF` are slow.

use std::collections::BTreeMap;
use std::ops::Range;

use top_6502::{BusError, Cpu, Direction, Lines, Proposal, Registers, Sally, Timing};

const FAST: u64 = 88;
const SLOW: u64 = 132;
/// Strobe and pin sample lead the end of the cycle by one master period.
const LEAD: u64 = 11;

fn cost(address: u16) -> u64 {
    if address < 0x0040 || (0x0280..=0x02ff).contains(&address) {
        SLOW
    } else {
        FAST
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bus {
    Halt,
    Wait(u16),
    Read(u16),
    Write(u16, u8),
}

use Bus::{Halt, Read, Wait, Write};

/// A boundary tick, the board time the slot takes, and what happened in it.
type Slot = (u64, u64, Bus);

const QUIET: Lines = Lines {
    irq_low: false,
    nmi_low: false,
    so_low: false,
};
const NMI: Lines = Lines {
    nmi_low: true,
    ..QUIET
};

struct Board {
    cpu: Cpu<Sally>,
    ram: BTreeMap<u16, u8>,
    now: u64,
    halt: Range<u64>,
    rdy_low: Range<u64>,
    /// An NMI pulse that the last pin sample missed, not yet delivered.
    staged_nmi: bool,
}

impl Board {
    fn new(program: &[u8]) -> Self {
        let mut ram = BTreeMap::from([(0x0280, 0x7f), (0xfffa, 0x00), (0xfffb, 0x30)]);
        for (address, &byte) in (0xf000..).zip(program) {
            ram.insert(address, byte);
        }
        Self {
            cpu: Cpu::new(Registers {
                pc: 0xf000,
                s: 0xff,
                ..Registers::ZERO
            }),
            ram,
            now: 0,
            halt: 0..0,
            rdy_low: 0..0,
            staged_nmi: false,
        }
    }

    /// Replace the CPU with a copy restored from its snapshot.
    fn reload(&mut self) {
        let mut restored = Cpu::<Sally>::new(Registers::ZERO);
        restored.restore(&self.cpu.snapshot()).unwrap();
        assert_eq!(restored.proposal(), self.cpu.proposal());
        assert_eq!(restored.in_flight(), self.cpu.in_flight());
        self.cpu = restored;
    }

    /// Deny the pending proposal. The hold itself carries no time.
    fn hold(&mut self, request: Proposal) {
        if std::mem::take(&mut self.staged_nmi) {
            self.cpu.hold(request.id, NMI).unwrap();
        }
        self.cpu.hold(request.id, QUIET).unwrap();
        assert_eq!(self.cpu.proposal(), Some(request));
    }

    fn step(&mut self) -> Slot {
        let start = self.now;
        let request = self.cpu.proposal().unwrap();
        let decoded = cost(request.pin_address);
        let (ticks, bus) = if self.halt.contains(&start) {
            self.hold(request);
            (FAST, Halt)
        } else if self.rdy_low.contains(&start) && request.would_read_now() {
            self.hold(request);
            (decoded, Wait(request.pin_address))
        } else {
            (decoded, self.cycle(request, decoded))
        };
        self.now += ticks;
        self.reload();
        (start, ticks, bus)
    }

    fn cycle(&mut self, request: Proposal, ticks: u64) -> Bus {
        let (id, grant) = (request.id, self.now);
        let (strobe, end) = (grant + ticks - LEAD, grant + ticks);
        self.cpu
            .grant(id, grant, Timing::timed(strobe, strobe, end))
            .unwrap();
        assert_eq!(self.cpu.proposal(), None);
        self.reload();
        assert_eq!(
            self.cpu.effect(id, strobe - 1, |_| unreachable!()),
            Err(BusError::PhaseNotDue),
        );
        let ram = &mut self.ram;
        let data = self
            .cpu
            .effect(id, strobe, |proposal| match proposal.direction {
                Direction::Read => ram.get(&proposal.pin_address).copied().unwrap_or(0xea),
                Direction::Write(byte) => {
                    ram.insert(proposal.pin_address, byte);
                    byte
                }
            })
            .unwrap()
            .data;
        let lines = if std::mem::take(&mut self.staged_nmi) {
            NMI
        } else {
            QUIET
        };
        self.cpu.sample(id, strobe, lines).unwrap();
        self.reload();
        assert_eq!(self.cpu.complete(id, end - 1), Err(BusError::PhaseNotDue));
        assert_eq!(self.cpu.complete(id, end), Ok(ticks));
        match request.direction {
            Direction::Read => Read(request.pin_address),
            Direction::Write(_) => Write(request.pin_address, data),
        }
    }

    fn run(&mut self, slots: usize) -> Vec<Slot> {
        (0..slots).map(|_| self.step()).collect()
    }
}

const INC_RIOT: &[u8] = &[0xee, 0x80, 0x02];
const LDA_RIOT: &[u8] = &[0xad, 0x80, 0x02];

#[test]
fn a7800_slow_accesses_stretch_only_their_own_cycle() {
    assert_eq!(
        Board::new(INC_RIOT).run(7),
        [
            (0, FAST, Read(0xf000)),
            (88, FAST, Read(0xf001)),
            (176, FAST, Read(0xf002)),
            (264, SLOW, Read(0x0280)),
            (396, SLOW, Write(0x0280, 0x7f)),
            (528, SLOW, Write(0x0280, 0x80)),
            (660, FAST, Read(0xf003)),
        ],
    );
}

/// The specification's example: a slow write granted at dot 24, a HALT request
/// at dot 28 and a release deadline at dot 64.
#[test]
fn a7800_slow_write_finishes_before_halt_and_resumes_on_the_grid() {
    const DOT: u64 = 22;
    let mut board = Board::new(INC_RIOT);
    board.halt = 28 * DOT..64 * DOT;
    let trace = board.run(16);
    assert_eq!(trace[5], (24 * DOT, SLOW, Write(0x0280, 0x80)));
    for (index, slot) in (0..).zip(&trace[6..15]) {
        assert_eq!(*slot, (30 * DOT + index * FAST, FAST, Halt));
    }
    assert_eq!(trace[15], (66 * DOT, FAST, Read(0xf003)));
}

#[test]
fn a7800_halt_request_around_a_boundary() {
    // Slot 1 is a fast read at 88, slot 5 a slow write at 528.
    let baseline = Board::new(INC_RIOT).run(7);
    for slot in [1, 2, 5, 6] {
        let boundary = baseline[slot].0;
        for from in [boundary - 1, boundary, boundary + 1] {
            let mut board = Board::new(INC_RIOT);
            board.halt = from..from + 3 * FAST;
            let trace = board.run(12);
            let first = slot + usize::from(from > boundary);
            assert_eq!(trace[..first], baseline[..first], "request at {from}");
            assert_eq!(trace[first].2, Halt, "request at {from}");
            let transfers: Vec<_> = trace
                .iter()
                .filter_map(|&(_, _, bus)| (bus != Halt).then_some(bus))
                .collect();
            for (transfer, expected) in transfers.iter().zip(&baseline) {
                assert_eq!(*transfer, expected.2, "request at {from}");
            }
        }
    }
}

#[test]
fn a7800_halt_between_rmw_writes_keeps_each_write_once() {
    let mut board = Board::new(INC_RIOT);
    board.halt = 528..528 + 2 * FAST;
    assert_eq!(
        board.run(8)[4..],
        [
            (396, SLOW, Write(0x0280, 0x7f)),
            (528, FAST, Halt),
            (616, FAST, Halt),
            (704, SLOW, Write(0x0280, 0x80)),
        ],
    );
}

#[test]
fn a7800_rdy_wait_uses_the_decoded_speed_and_halt_the_fast_one() {
    let mut board = Board::new(LDA_RIOT);
    board.rdy_low = 264..264 + 2 * SLOW;
    assert_eq!(
        board.run(6)[3..],
        [
            (264, SLOW, Wait(0x0280)),
            (396, SLOW, Wait(0x0280)),
            (528, SLOW, Read(0x0280)),
        ],
    );

    // HALT wins while both lines are low.
    let mut board = Board::new(LDA_RIOT);
    board.halt = 264..440;
    board.rdy_low = 264..600;
    assert_eq!(
        board.run(8)[3..],
        [
            (264, FAST, Halt),
            (352, FAST, Halt),
            (440, SLOW, Wait(0x0280)),
            (572, SLOW, Wait(0x0280)),
            (704, SLOW, Read(0x0280)),
        ],
    );
}

/// A DLI at the release deadline, with and without WSYNC still holding the CPU,
/// is latched ahead of the first resumed cycle.
#[test]
fn a7800_dli_at_release_precedes_the_first_resumed_cycle() {
    for waits in [0, 3] {
        let mut board = Board::new(&[]);
        board.halt = 2 * FAST..5 * FAST;
        board.rdy_low = 2 * FAST..(5 + waits) * FAST;
        board.run(5);
        board.staged_nmi = true;
        for _ in 0..waits {
            assert!(matches!(board.step().2, Wait(0xf001)));
        }
        let resumed = board.run(8);
        assert_eq!(resumed[0].2, Read(0xf001));
        assert_eq!(resumed[7].2, Read(0xfffa));
    }
}

/// A pulse that crosses a hold after a granted access is delivered in order
/// through `hold`, where the edge stays latched.
#[test]
fn a7800_nmi_pulse_inside_halt_is_retained() {
    let mut board = Board::new(&[]);
    board.run(2);
    board.staged_nmi = true;
    board.halt = board.now..board.now + 4 * FAST;
    board.run(4);
    assert!(!board.staged_nmi);
    let resumed = board.run(8);
    assert_eq!(resumed[0].2, Read(0xf001));
    assert_eq!(resumed[7].2, Read(0xfffa));
}

#[test]
fn a7800_dense_halts_do_not_change_transfers() {
    // JSR $F006, then INC $0280 and INC $00 (TIA).
    let program = [0x20, 0x06, 0xf0, 0, 0, 0, 0xee, 0x80, 0x02, 0xe6, 0x00];
    let mut baseline = Board::new(&program);
    let expected: Vec<_> = baseline.run(17).iter().map(|slot| slot.2).collect();
    for phase in 0..4 {
        let mut board = Board::new(&program);
        let mut transfers = Vec::new();
        for slot in 0.. {
            let held = (slot + phase) % 4 < 2;
            board.halt = if held { board.now..board.now + 1 } else { 0..0 };
            let bus = board.step().2;
            if bus != Halt {
                transfers.push(bus);
            }
            if transfers.len() == expected.len() {
                break;
            }
        }
        assert_eq!(transfers, expected);
        assert_eq!(board.cpu.snapshot(), baseline.cpu.snapshot());
    }
}
