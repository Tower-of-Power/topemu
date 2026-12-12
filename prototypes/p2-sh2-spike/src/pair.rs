// SPDX-License-Identifier: MPL-2.0

use crate::sh2::{merge_word, Access, Cpu, Reply, Request, BYPASS};

pub const CODE: u32 = 0x80;
pub const FRAME: u32 = 0x0010_0000;
pub const FLAG: u32 = 0x0020_0000;
const SDRAM_BYTES: usize = 256 * 1024;
pub const BANK_BYTES: u32 = 128 * 1024;
const STUB_PERIOD: u64 = 96;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Resource {
    Local,
    XBus,
    Comm,
}

#[derive(Debug)]
pub struct Table {
    // One bit per master that can affect the resource of this phase.
    touchers: [u8; 3],
    local_steps: u64,
}

pub const EXACT: Table = Table {
    touchers: [0b111; 3],
    local_steps: 1,
};

pub const FAST: Table = Table {
    touchers: [0, 0b011, 0b111],
    local_steps: u64::MAX,
};

impl Table {
    fn until(&self, phase: Phase, id: usize, candidates: [Candidate; 3], target: u64) -> u64 {
        let mut peers = self.touchers[phase.resource() as usize] & !(1 << id);
        let mut until = target;
        while peers != 0 {
            let other = peers.trailing_zeros() as usize;
            peers &= peers - 1;
            // The chosen phase may run at a tie. The phase picker orders ties.
            until = until.min(candidates[other].at.saturating_add(1));
        }
        until
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Flight {
    req: Request,
    effect: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    Effect(Flight),
    #[default]
    Local,
    Start(Request),
}

impl Phase {
    fn priority(self) -> u8 {
        match self {
            Self::Effect(_) => 0,
            Self::Local => 1,
            Self::Start(_) => 2,
        }
    }

    fn resource(self) -> Resource {
        match self {
            Self::Local => Resource::Local,
            Self::Start(req) | Self::Effect(Flight { req, .. }) => resource(req),
        }
    }
}

fn resource(req: Request) -> Resource {
    if req.addr & !BYPASS == FLAG {
        Resource::Comm
    } else {
        Resource::XBus
    }
}

#[derive(Clone, Copy)]
struct Candidate {
    at: u64,
    phase: Phase,
}

impl Candidate {
    fn precedes(self, rhs: Self) -> bool {
        (self.at, self.phase.priority()) < (rhs.at, rhs.phase.priority())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Bus {
    sdram: Vec<u32>,
    frames: Vec<u32>,
    flag: u32,
    free: [u64; 3],
}

impl Bus {
    fn new(program: &[u16]) -> Self {
        let mut sdram: Vec<u32> = (0..(SDRAM_BYTES / 4) as u32)
            .map(|i| i.wrapping_mul(0x1234_5679))
            .collect();
        for (i, &op) in program.iter().enumerate() {
            let addr = CODE + (2 * i) as u32;
            let word = &mut sdram[(addr / 4) as usize];
            *word = merge_word(*word, addr, u32::from(op));
        }
        Self {
            sdram,
            frames: vec![0; 2 * BANK_BYTES as usize / 4],
            flag: 0,
            free: [0; 3],
        }
    }

    fn grant_at(&self, req: Request, now: u64, stub: bool) -> u64 {
        let first = now.max(self.free[resource(req) as usize]);
        if stub {
            first.next_multiple_of(3)
        } else {
            first
        }
    }

    fn start(&mut self, req: Request, grant: u64, stub: bool) -> Flight {
        let addr = req.addr & !BYPASS;
        let clocks = match req.access {
            _ if stub => 12,
            _ if addr == FLAG => 3,
            Access::StoreWord(_) | Access::StoreLong(_) if addr >= FRAME => 5,
            Access::StoreWord(_) => 2,
            Access::StoreLong(_) => 4,
            Access::Fill | Access::Load => 12,
        };
        let effect = grant + clocks;
        self.free[resource(req) as usize] = effect;
        Flight { req, effect }
    }

    fn finish(&mut self, req: Request) -> Reply {
        let addr = req.addr & !BYPASS;
        if addr == FLAG {
            return match req.access {
                Access::Load => Reply::Value(self.flag),
                Access::StoreWord(value) => {
                    self.flag = value;
                    Reply::Written
                }
                _ => unreachable!("unsupported flag access"),
            };
        }

        let (bank, offset) = if addr >= FRAME {
            (&mut self.frames, addr - FRAME)
        } else {
            (&mut self.sdram, addr)
        };
        let word = (offset / 4) as usize;
        match req.access {
            Access::Fill => {
                let mut data = [0; 4];
                // Four longwords in one synthetic burst. The requested
                // longword arrives last, wrapping within the cache line.
                for beat in 1..=4 {
                    let slot = (word + beat) & 3;
                    data[slot] = bank[(word & !3) | slot];
                }
                Reply::Line(data)
            }
            Access::Load => Reply::Value(bank[word]),
            Access::StoreWord(value) => {
                bank[word] = merge_word(bank[word], addr, value);
                Reply::Written
            }
            Access::StoreLong(value) => {
                bank[word] = value;
                Reply::Written
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub insns: u64,
    pub sh2_bus: u64,
    pub stub_bus: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Event {
    master: usize,
    at: u64,
    phase: Phase,
    reply: Option<Reply>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pair {
    cpu: [Cpu; 2],
    bus: Bus,
    phases: [Phase; 2],
    stub_at: u64,
    stub_value: u32,
    stub_flight: Option<Flight>,
    bus_counts: [u64; 3],
    trace: [Vec<Event>; 3],
}

impl Pair {
    pub fn new(program: &[u16], regs: [[u32; 16]; 2], stub: bool) -> Self {
        Self {
            cpu: regs.map(|r| Cpu::new(CODE, r)),
            bus: Bus::new(program),
            phases: [Phase::Local; 2],
            stub_at: if stub { 0 } else { u64::MAX },
            stub_value: 1,
            stub_flight: None,
            bus_counts: [0; 3],
            trace: Default::default(),
        }
    }

    pub fn counts(&self) -> Counts {
        Counts {
            insns: self.cpu[0].retired + self.cpu[1].retired,
            sh2_bus: self.bus_counts[0] + self.bus_counts[1],
            stub_bus: self.bus_counts[2],
        }
    }

    fn candidate(&self, phase: Phase, now: u64, stub: bool) -> Candidate {
        let at = match phase {
            Phase::Local => now,
            Phase::Start(req) => self.bus.grant_at(req, now, stub),
            Phase::Effect(flight) => flight.effect,
        };
        Candidate { at, phase }
    }

    /// Merged, single-threaded pair loop. The third source is a scripted
    /// 68000 write master, present only in the COMM workload.
    pub fn run<const TRACE: bool>(&mut self, table: &Table, target: u64) {
        loop {
            let a = self.candidate(self.phases[0], self.cpu[0].now, false);
            let b = self.candidate(self.phases[1], self.cpu[1].now, false);
            let c = if let Some(flight) = self.stub_flight {
                self.candidate(Phase::Effect(flight), self.stub_at, true)
            } else if self.stub_at < target {
                self.candidate(
                    Phase::Start(Request {
                        access: Access::StoreWord(self.stub_value),
                        addr: FLAG,
                    }),
                    self.stub_at,
                    true,
                )
            } else {
                self.candidate(Phase::Local, u64::MAX, true)
            };
            let (mut id, mut next) = if b.precedes(a) { (1, b) } else { (0, a) };
            if c.precedes(next) {
                (id, next) = (2, c);
            }
            if next.at >= target {
                break;
            }

            let until = table.until(next.phase, id, [a, b, c], target);
            assert!(next.at < until);
            let reply = match next.phase {
                Phase::Local => {
                    if let Some(req) = self.cpu[id].run_private(until, table.local_steps) {
                        self.phases[id] = Phase::Start(req);
                    }
                    continue;
                }
                Phase::Start(req) => {
                    let flight = self.bus.start(req, next.at, id == 2);
                    self.bus_counts[id] += 1;
                    if id == 2 {
                        self.stub_flight = Some(flight);
                    } else {
                        self.phases[id] = Phase::Effect(flight);
                    }
                    None
                }
                Phase::Effect(flight) => {
                    let reply = self.bus.finish(flight.req);
                    if id == 2 {
                        self.stub_flight = None;
                        self.stub_at =
                            (self.stub_at + STUB_PERIOD).max(next.at.next_multiple_of(3));
                        self.stub_value ^= 1;
                    } else {
                        self.cpu[id].complete(reply, next.at);
                        self.phases[id] = Phase::Local;
                    }
                    Some(reply)
                }
            };
            if TRACE {
                self.trace[next.phase.resource() as usize].push(Event {
                    master: id,
                    at: next.at,
                    phase: next.phase,
                    reply,
                });
            }
        }
    }
}
