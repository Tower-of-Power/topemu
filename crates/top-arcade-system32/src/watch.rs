// SPDX-License-Identifier: MPL-2.0
//! Waiting loops of the sound CPU. Guard 6 of `play.rs`.
//!
//! The sound program spends most of its time in a loop that looks at a flag
//! in shared RAM and at the status of an FM chip. [`Watch`] sees every bus
//! cycle of the Z80. It takes a state where the program jumps back and
//! compares the next visits of the same opcode fetch with it. A turn is
//! proven if
//!
//! 1. the two states are the same but for the clock, the count of bus cycles
//!    and the refresh row ([`top_z80::Turn`]);
//! 2. between them the Z80 only read ROM, shared RAM and FM status ports,
//!    wrote nothing, acknowledged nothing and fetched no `ED`, the prefix of
//!    the instruction that reads R;
//! 3. the main CPU did not write to the shared RAM, to the reset and bank
//!    latch or to the sound interrupt;
//! 4. the interrupt line has the level that it had, and each chip still shows
//!    the one status byte that all reads of the turn gave.
//!
//! Each further turn is then the same until the first tick at which a polled
//! chip or the interrupt of FM A can change, or the main CPU does one of the
//! three things above.

use top_bus::{CycleKind, CycleReq};
use top_z80::{Turn, Z80, Z80State};

/// Opcode fetches in the longest turn that is worth a proof.
const LONGEST: u32 = 64;
/// Turns to compare before the next pause.
const TRIES: u32 = 3;
/// Jumps back to let pass between two attempts, at first and at most.
const PAUSE: [u32; 2] = [4, 64];

/// A proven turn, and the first tick that it does not hold for.
#[derive(Clone, Copy)]
pub(super) struct Proof {
    pub turn: Turn,
    pub limit: u64,
}

/// The last status read of an FM chip since the head of the loop.
#[derive(Clone, Copy)]
pub(super) struct Poll {
    /// Z80 clock of the data edge.
    pub clock: u64,
    pub value: u8,
}

#[derive(Default)]
pub(super) struct Watch {
    /// The Z80 has just fetched the head of the loop.
    met: bool,
    /// State and interrupt level at the last visit of the head.
    start: Option<(Z80State, bool)>,
    head: u32,
    /// Address of the last opcode fetch.
    last: u32,
    fetches: u32,
    /// The turn did something that the next one might not repeat.
    dirty: bool,
    pub polls: [Option<Poll>; 2],
    tries: u32,
    /// Jumps back to ignore, and how many after the next failure.
    rest: u32,
    pause: u32,
    proof: Option<Proof>,
}

impl Watch {
    pub const fn proof(&self) -> Option<Proof> {
        self.proof
    }

    /// Look at a bus cycle of the Z80 with its data edge at clock `at`.
    pub fn see(&mut self, req: &CycleReq, data: u8, at: u64) {
        match req.kind {
            CycleKind::Fetch => self.fetch(req.addr, data),
            CycleKind::Read => self.dirty |= (0xc000..0xe000).contains(&req.addr),
            CycleKind::IoRead => {
                let [port, ..] = req.addr.to_le_bytes();
                if !(0x80..=0x9f).contains(&port) {
                    self.dirty = true;
                    return;
                }
                let poll = &mut self.polls[usize::from(port >> 4 & 1)];
                self.dirty |= poll.is_some_and(|last| last.value != data);
                *poll = Some(Poll {
                    clock: at,
                    value: data,
                });
            }
            _ => self.dirty = true,
        }
    }

    fn fetch(&mut self, addr: u32, data: u8) {
        let back = addr < self.last;
        self.last = addr;
        self.dirty |= data == 0xed || (0xc000..0xe000).contains(&addr);
        if self.proof.is_some() {
            return;
        }
        if self.start.is_none() {
            if back && self.rest == 0 {
                self.head = addr;
                self.met = true;
            }
            self.rest -= u32::from(back && self.rest != 0);
        } else {
            self.fetches += 1;
            self.met = addr == self.head;
            if self.met {
                self.fetches = 0;
            } else if self.fetches > LONGEST {
                self.give_up();
            }
        }
    }

    fn give_up(&mut self) {
        self.start = None;
        self.tries = 0;
        self.fetches = 0;
        self.pause = (2 * self.pause).clamp(PAUSE[0], PAUSE[1]);
        self.rest = self.pause;
    }

    /// Whether the Z80 must stop here for [`Self::turn`].
    pub const fn met(&self) -> bool {
        self.met
    }

    /// The Z80 stands at the head of the loop. Compare it with the last
    /// visit, and take the present state if the turn did not repeat.
    pub fn turn(&mut self, cpu: &Z80, level: bool) -> Option<Turn> {
        self.met = false;
        let turn = self
            .start
            .as_ref()
            .filter(|(_, before)| !self.dirty && *before == level)
            .and_then(|(state, _)| cpu.turn_since(state));
        if turn.is_none() {
            if self.start.is_some() && self.tries >= TRIES {
                self.give_up();
            } else {
                self.tries += 1;
                self.start = Some((*cpu.state(), level));
            }
            self.dirty = false;
            self.polls = [None; 2];
        }
        turn
    }

    /// The turn did repeat, but a chip cannot tell for how long.
    pub fn doubt(&mut self) {
        self.tries += 1;
        if self.tries > TRIES {
            self.give_up();
        }
    }

    /// The turn repeats up to this tick.
    pub fn prove(&mut self, turn: Turn, limit: u64) {
        self.proof = Some(Proof { turn, limit });
        self.pause = 0;
    }

    /// Something that the loop can see is about to change. Returns whether
    /// it ends a proof.
    pub fn disturb(&mut self) -> bool {
        self.met = false;
        self.start = None;
        self.tries = 0;
        self.proof.take().is_some()
    }
}
