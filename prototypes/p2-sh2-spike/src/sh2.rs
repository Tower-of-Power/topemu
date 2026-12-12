// SPDX-License-Identifier: MPL-2.0

pub const BYPASS: u32 = 0x2000_0000;
const INVALID_TAG: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Invalid,
    Nop,
    AddImm,
    Add,
    Xor,
    Mov,
    Load,
    LoadPost,
    StoreWord,
    StoreLong,
    Compare,
    Branch,
    BranchTrue,
    BranchFalse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Op {
    kind: Kind,
    raw: u16,
}

impl Op {
    const INVALID: Self = Self {
        kind: Kind::Invalid,
        raw: 0,
    };

    fn decode(raw: u16) -> Self {
        let kind = match raw {
            0x0009 => Kind::Nop,
            0x7000..=0x7fff => Kind::AddImm,
            0xa000..=0xafff => Kind::Branch,
            0x8900..=0x89ff => Kind::BranchTrue,
            0x8b00..=0x8bff => Kind::BranchFalse,
            _ => match raw & 0xf00f {
                0x300c => Kind::Add,
                0x200a => Kind::Xor,
                0x6003 => Kind::Mov,
                0x6002 => Kind::Load,
                0x6006 => Kind::LoadPost,
                0x2001 => Kind::StoreWord,
                0x2002 => Kind::StoreLong,
                0x3000 => Kind::Compare,
                _ => Kind::Invalid,
            },
        };
        Self { kind, raw }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Line {
    tag: u32,
    data: [u32; 4],
    decoded: [Op; 8],
}

impl Line {
    const EMPTY: Self = Self {
        tag: INVALID_TAG,
        data: [0; 4],
        decoded: [Op::INVALID; 8],
    };

    fn decode_word(&mut self, word: usize) {
        self.decoded[2 * word] = Op::decode((self.data[word] >> 16) as u16);
        self.decoded[2 * word + 1] = Op::decode(self.data[word] as u16);
    }
}

// A set bit marks the higher-numbered way as newer in each pair:
// 01, 02, 03, 12, 13, 23.
// All-zero order makes way 3 oldest. Touching a way rewrites its three pairs.
const LOWER_WAY: [u8; 4] = [0b000111, 0b011000, 0b100000, 0];
const HIGHER_WAY: [u8; 4] = [0, 0b000001, 0b001010, 0b110100];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Set {
    ways: [Line; 4],
    lru: u8,
}

impl Set {
    fn touch(&mut self, way: usize) {
        self.lru = (self.lru & !LOWER_WAY[way]) | HIGHER_WAY[way];
    }

    fn find(&mut self, tag: u32) -> Option<&mut Line> {
        let way = self.ways.iter().position(|line| line.tag == tag)?;
        self.touch(way);
        Some(&mut self.ways[way])
    }

    fn replace(&mut self, tag: u32, data: [u32; 4]) {
        let way = (0..4)
            .find(|&way| self.lru & (LOWER_WAY[way] | HIGHER_WAY[way]) == LOWER_WAY[way])
            .expect("consistent pairwise order");
        let line = &mut self.ways[way];
        line.tag = tag;
        line.data = data;
        for word in 0..4 {
            line.decode_word(word);
        }
        self.touch(way);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Cache([Set; 64]);

impl Cache {
    fn new() -> Self {
        Self(
            [Set {
                ways: [Line::EMPTY; 4],
                lru: 0,
            }; 64],
        )
    }

    fn set(&mut self, addr: u32) -> &mut Set {
        &mut self.0[((addr >> 4) & 63) as usize]
    }

    fn get(&mut self, addr: u32) -> Option<&mut Line> {
        self.set(addr).find(addr >> 10)
    }

    fn fill(&mut self, addr: u32, data: [u32; 4]) {
        self.set(addr).replace(addr >> 10, data);
    }

    fn store(&mut self, addr: u32, data: u32, word: bool) {
        if let Some(line) = self.get(addr) {
            let i = ((addr >> 2) & 3) as usize;
            line.data[i] = if word {
                merge_word(line.data[i], addr, data)
            } else {
                data
            };
            line.decode_word(i);
        }
    }
}

pub fn merge_word(old: u32, addr: u32, value: u32) -> u32 {
    let shift = (2 - (addr & 2)) * 8;
    (old & !(0xffff << shift)) | ((value & 0xffff) << shift)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fetched {
    op: Op,
    addr: u32,
    secondary: bool,
    quiet: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FetchQueue {
    entries: [Fetched; 4],
    head: u8,
    len: u8,
    next: u32,
}

impl FetchQueue {
    fn new(pc: u32) -> Self {
        Self {
            entries: [Fetched {
                op: Op::INVALID,
                addr: 0,
                secondary: false,
                quiet: false,
            }; 4],
            head: 0,
            len: 0,
            next: pc,
        }
    }

    fn push(&mut self, op: Op, secondary: bool, quiet: bool) {
        self.entries[((self.head + self.len) & 3) as usize] = Fetched {
            op,
            addr: self.next,
            secondary,
            quiet,
        };
        self.len += 1;
        self.next = self.next.wrapping_add(2);
    }

    fn pop(&mut self) -> Fetched {
        let entry = self.entries[self.head as usize];
        self.head = (self.head + 1) & 3;
        self.len -= 1;
        entry
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Fill,
    Load,
    StoreWord(u32),
    StoreLong(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub access: Access,
    pub addr: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    Line([u32; 4]),
    Value(u32),
    Written,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Idle,
    Exec,
    AccessReady(Request),
    AccessDone(Request, Reply),
    WriteBack(u32),
    Refill,
    FillReady(Request),
    FillDone([u32; 4]),
    Charge,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cpu {
    pub r: [u32; 16],
    pub now: u64,
    pub retired: u64,
    t: bool,
    queue: FetchQueue,
    cache: Cache,
    step: Step,
    delay_target: Option<u32>,
    redirect: Option<u32>,
    clocks: u64,
    dest: usize,
    entering: bool,
}

impl Cpu {
    pub fn new(pc: u32, r: [u32; 16]) -> Self {
        Self {
            r,
            now: 0,
            retired: 0,
            t: false,
            queue: FetchQueue::new(pc),
            cache: Cache::new(),
            step: Step::Refill,
            delay_target: None,
            redirect: None,
            clocks: 0,
            dest: 0,
            entering: true,
        }
    }

    fn fetch_from_cache(&mut self, quiet: bool) -> bool {
        let addr = self.queue.next;
        let Some(line) = self.cache.get(addr) else {
            return false;
        };
        let word = ((addr >> 1) & 7) as usize;
        self.queue.push(line.decoded[word], false, quiet);
        if word & 1 == 0 {
            self.queue.push(line.decoded[word + 1], true, true);
        }
        true
    }

    pub fn complete(&mut self, reply: Reply, end: u64) {
        self.now = end;
        self.step = match (self.step, reply) {
            (Step::FillReady(_), Reply::Line(data)) => Step::FillDone(data),
            (Step::AccessReady(req), reply) => Step::AccessDone(req, reply),
            _ => unreachable!("reply without a matching request"),
        };
    }

    fn exec(&mut self) {
        let insn = self.queue.pop();
        let raw = insn.op.raw;
        let n = ((raw >> 8) & 15) as usize;
        let m = ((raw >> 4) & 15) as usize;
        let imm = i32::from(raw as i8);
        self.redirect = self.delay_target.take();
        self.clocks = 1;
        self.step = Step::Refill;
        match insn.op.kind {
            Kind::Nop => {}
            Kind::AddImm => self.r[n] = self.r[n].wrapping_add_signed(imm),
            Kind::Add => self.r[n] = self.r[n].wrapping_add(self.r[m]),
            Kind::Xor => self.r[n] ^= self.r[m],
            Kind::Mov => self.r[n] = self.r[m],
            Kind::Compare => self.t = self.r[n] == self.r[m],
            Kind::Branch => {
                let disp = i32::from((raw << 4) as i16 >> 4);
                self.delay_target = Some(insn.addr.wrapping_add(4).wrapping_add_signed(2 * disp));
                self.clocks = 2;
            }
            Kind::BranchTrue | Kind::BranchFalse => {
                if self.t == (insn.op.kind == Kind::BranchTrue) {
                    self.redirect = Some(insn.addr.wrapping_add(4).wrapping_add_signed(2 * imm));
                    self.clocks = 3;
                }
            }
            Kind::Load | Kind::LoadPost => {
                let addr = self.r[m];
                self.dest = n;
                if insn.op.kind == Kind::LoadPost && n != m {
                    self.r[m] = addr.wrapping_add(4);
                }
                self.step = if addr & BYPASS == 0 {
                    match self.cache.get(addr) {
                        Some(line) => Step::WriteBack(line.data[((addr >> 2) & 3) as usize]),
                        None => Step::AccessReady(Request {
                            access: Access::Fill,
                            addr,
                        }),
                    }
                } else {
                    Step::AccessReady(Request {
                        access: Access::Load,
                        addr,
                    })
                };
            }
            Kind::StoreWord | Kind::StoreLong => {
                let access = if insn.op.kind == Kind::StoreWord {
                    Access::StoreWord(self.r[m])
                } else {
                    Access::StoreLong(self.r[m])
                };
                self.step = Step::AccessReady(Request {
                    access,
                    addr: self.r[n],
                });
            }
            Kind::Invalid => panic!("unsupported opcode {raw:#06x} at {:#x}", insn.addr),
        }
    }

    fn resume_access(&mut self, req: Request, reply: Reply) {
        self.step = match (req.access, reply) {
            (Access::Load, Reply::Value(value)) => Step::WriteBack(value),
            (Access::Fill, Reply::Line(data)) => {
                self.cache.fill(req.addr, data);
                Step::WriteBack(data[((req.addr >> 2) & 3) as usize])
            }
            (Access::StoreWord(value) | Access::StoreLong(value), Reply::Written) => {
                if req.addr & BYPASS == 0 {
                    self.cache
                        .store(req.addr, value, matches!(req.access, Access::StoreWord(_)));
                }
                Step::Refill
            }
            _ => unreachable!("access and reply disagree"),
        };
    }

    // Runs private work up to the first external request, cut, or step limit.
    // Atomic private transitions fall through without another dispatcher turn.
    pub fn run_private(&mut self, until: u64, mut steps: u64) -> Option<Request> {
        while self.now < until && steps != 0 {
            match self.step {
                Step::Idle => {
                    // The production interrupt sample belongs here.
                    self.step = Step::Exec;
                    self.exec();
                }
                Step::AccessDone(req, reply) => self.resume_access(req, reply),
                Step::FillDone(data) => {
                    self.cache.fill(self.queue.next, data);
                    assert!(self.fetch_from_cache(false));
                    self.step = Step::Charge;
                }
                _ => {}
            }
            if let Step::WriteBack(value) = self.step {
                self.r[self.dest] = value;
                self.step = Step::Refill;
            }
            if self.step == Step::Refill {
                if self.queue.len < 2 && !self.fetch_from_cache(true) {
                    self.step = Step::FillReady(Request {
                        access: Access::Fill,
                        addr: self.queue.next,
                    });
                } else {
                    self.step = Step::Charge;
                }
            }
            match self.step {
                Step::AccessReady(req) | Step::FillReady(req) => return Some(req),
                Step::Charge => {
                    if self.entering {
                        self.entering = false;
                    } else {
                        self.now += self.clocks;
                        self.retired += 1;
                        steps -= 1;
                        if let Some(target) = self.redirect.take() {
                            self.queue = FetchQueue::new(target);
                        }
                    }
                    self.step = if self.queue.len == 0 {
                        Step::Refill
                    } else {
                        Step::Idle
                    };
                }
                _ => unreachable!("private step failed to advance"),
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_keeps_data_and_evicts_the_oldest_way() {
        let mut cache = Cache::new();
        for tag in 0..4 {
            cache.fill(tag * 1024, [tag; 4]);
        }
        let set = cache.set(0);
        assert_eq!(set.ways.map(|line| line.tag), [3, 2, 1, 0]);

        assert_eq!(cache.get(0).unwrap().data, [0; 4]); // Make tag 0 newest.
        cache.store(2, 0x0009, true);
        assert_eq!(cache.get(0).unwrap().decoded[1].kind, Kind::Nop);
        assert_eq!(cache.get(0).unwrap().data[0], 9);
        cache.store(5 * 1024, 0x1234, false);
        assert!(cache.get(5 * 1024).is_none()); // A store never allocates.

        cache.fill(4 * 1024, [4; 4]);
        assert!(cache.get(1024).is_none());
        assert_eq!(cache.get(0).unwrap().data[0], 9);
        assert_eq!(cache.get(4 * 1024).unwrap().data, [4; 4]);
    }
}
