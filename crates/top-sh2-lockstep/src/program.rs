// SPDX-License-Identifier: MPL-2.0
//! Random program generator.
//!
//! A program is a list of self-contained items. Each item assembles at a
//! known base address, so removing an item (for minimisation) keeps every
//! other item valid. Register roles keep every access aligned and inside
//! the data window, so neither model meets an address error.
//!
//! | register | role |
//! |---|---|
//! | R0 | index / scratch; every item that needs it sets it first |
//! | R1–R7 | data; R6 is the loop counter of loop items |
//! | R8 | long pointer (post-increment/pre-decrement by 4 only) |
//! | R9 | word pointer, R10 byte pointer |
//! | R11, R12 | MAC.L operand pointers |
//! | R13 | MAC.W pointer (always `@R13+,@R13+`) |
//! | R14 | cache-through long pointer |
//! | R15 | stack |

use std::fmt::Write as _;

/// Deterministic xorshift64*.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    /// Seeded generator (seed 0 is remapped).
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    /// Next 64 random bits.
    pub fn bits(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform in `0..n`.
    pub fn below(&mut self, n: u32) -> u32 {
        (self.bits() % u64::from(n.max(1))) as u32
    }
    /// True with probability `p` percent.
    pub fn pct(&mut self, p: u32) -> bool {
        self.below(100) < p
    }
}

/// Reset vector table.
pub const RESET: u32 = 0x0000_0000;
/// Program body.
pub const BODY: u32 = 0x0600_0000;
/// Exception handlers.
pub const HANDLERS: u32 = 0x0600_2000;
/// VBR.
pub const VBR: u32 = 0x0600_3000;
/// Data window.
pub const DATA: u32 = 0x0600_4000;
/// Data window size.
pub const DATA_LEN: u32 = 0x1000;
/// Initial stack pointer.
pub const STACK: u32 = 0x0600_7F00;
/// Mailbox of the simulated peer SH-2 (cache-through, outside the data
/// window). A long written here is an address: the peer writes
/// `address ^ PEER_XOR` there `Program::peer_delay` clocks after the
/// mailbox write ends.
pub const MAILBOX: u32 = 0x2600_5000;
/// What the peer writes.
pub const PEER_XOR: u32 = 0xA5A5_A5A5;
/// FRT output-compare vector the FRT item programs into VCRC.
pub const FRT_VECTOR: u8 = 0x60;

const NOP: u16 = 0x0009;

/// One self-contained program fragment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// Fixed words with no address dependence.
    Words(Vec<u16>, &'static str),
    /// `BT`/`BF` (non-delayed) over `skip` filler words.
    CondBranch { bt: bool, fill: Vec<u16> },
    /// `BT/S`/`BF/S` with a slot, over `fill`.
    CondDelayed { bt: bool, slot: u16, fill: Vec<u16> },
    /// `BRA` with a slot, over `fill` (never executed).
    Bra { slot: u16, fill: Vec<u16> },
    /// `BSR` to an inline subroutine `body` ending in RTS with `rts_slot`.
    Bsr {
        slot: u16,
        body: Vec<u16>,
        rts_slot: u16,
    },
    /// `kind` 0: `MOVA` to an aligned label, `JMP @R0`. `kind` 1:
    /// `MOV #off,R1; BRAF R1`. Both with a slot, over `fill`.
    Indirect { kind: u8, slot: u16, fill: Vec<u16> },
    /// Bounded loop: `MOV #n,R6; L: body; DT R6; BF L`.
    Loop { n: u8, body: Vec<u16> },
    /// `MOV.L @(d,PC),R0` of a literal, then `words` (that use R0).
    Literal {
        value: u32,
        words: Vec<u16>,
        what: &'static str,
    },
    /// Overwrite the instruction `ahead` words after the store with `new`.
    SelfModify { new_op: u8, ahead: u8 },
    /// ADR-0004 §6.3 "the other SH-2 writing memory a cached line
    /// covers": cache the line at R8, ask the peer (mailbox) to write that
    /// longword, wait `wait` loop iterations, read it cached (stale) and
    /// through the cache-through alias (new).
    PeerWrite { wait: u8 },
    /// ADR-0004 §6.3 "a timer compare inside a cache miss": program FRT
    /// compare A (φ/8, CCLRA, OCRA = `ocr`, interrupt level 10, vector
    /// `FRT_VECTOR`, enabled), clear FRC, then after `pad` NOPs miss the
    /// cache on a line no other item caches. The handler disables the
    /// interrupt.
    FrtCompare { ocr: u8, pad: u8 },
}

/// Bus cost profile (SH-2 clocks per external access).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Costs {
    /// Read of the program/data region, per access (fills: per beat).
    pub read: u32,
    /// Write of the program/data region.
    pub write: u32,
    /// Any access to the reset vectors.
    pub boot: u32,
}

/// One generated test case.
#[derive(Clone, Debug)]
pub struct Program {
    /// Seed it came from.
    pub seed: u64,
    /// Body items.
    pub items: Vec<Item>,
    /// Initial R0–R14 (R15 comes from the reset vector).
    pub regs: [u32; 15],
    /// Initial SR (I is forced to 0 so that IRL can be accepted).
    pub sr: u32,
    /// Initial GBR, MACH, MACL, PR.
    pub gbr: u32,
    /// MACH.
    pub mach: u32,
    /// MACL.
    pub macl: u32,
    /// PR.
    pub pr: u32,
    /// IRL assertion: (clocks after the first body instruction, level).
    pub irl: Option<(u64, u8)>,
    /// Bus costs.
    pub costs: Costs,
    /// Data window contents.
    pub data: Vec<u8>,
    /// Clocks from the end of a mailbox write to the peer's write.
    pub peer_delay: u64,
}

/// An assembled image.
#[derive(Clone, Debug)]
pub struct Image {
    /// (address, bytes) segments.
    pub segments: Vec<(u32, Vec<u8>)>,
    /// Address of the terminating `BRA .`.
    pub end: u32,
}

fn words_to_bytes(w: &[u16]) -> Vec<u8> {
    w.iter().flat_map(|x| x.to_be_bytes()).collect()
}

fn bra(from: u32, to: u32) -> u16 {
    let d = (to.wrapping_sub(from.wrapping_add(4)) as i32) >> 1;
    0xA000 | (d as u16 & 0xFFF)
}

impl Item {
    /// Assemble at `base`.
    #[must_use]
    pub fn emit(&self, base: u32) -> Vec<u16> {
        match self {
            Item::Words(w, _) => w.clone(),
            Item::CondBranch { bt, fill } => {
                // No slot: target = P + 4 + 2d lands after the fill when
                // d = len - 1.
                let d = (fill.len() as i32 - 1) as u16 & 0xFF;
                let mut v = vec![if *bt { 0x8900 } else { 0x8B00 } | d];
                v.extend(fill);
                v
            }
            Item::CondDelayed { bt, slot, fill } => {
                // Target = P + 4 + 2d: skip the fill after the slot.
                let mut v = vec![if *bt { 0x8D00 } else { 0x8F00 } | fill.len() as u16, *slot];
                v.extend(fill);
                v
            }
            Item::Bra { slot, fill } => {
                let mut v = vec![0xA000 | fill.len() as u16, *slot];
                v.extend(fill);
                v
            }
            Item::Bsr {
                slot,
                body,
                rts_slot,
            } => {
                // BSR L; slot; BRA over; NOP; L: body; RTS; rts_slot; over:
                let mut v = vec![0xB002, *slot, 0, NOP];
                v.extend(body);
                v.extend([0x000B, *rts_slot]);
                let over = base + 2 * v.len() as u32;
                v[2] = bra(base + 4, over);
                v
            }
            Item::Indirect { kind, slot, fill } => {
                if *kind == 1 {
                    return Item::braf_form(base, *slot, fill);
                }
                // [pad] MOVA L,R0; JMP @R0; slot; fill; [pad]; L:
                let mut v = Vec::new();
                let mut a = base;
                if a & 2 != 0 {
                    v.push(NOP);
                    a += 2;
                }
                let mova_at = a;
                v.push(0); // MOVA placeholder
                v.push(0x402B);
                v.push(*slot);
                v.extend(fill);
                let mut lab = base + 2 * v.len() as u32;
                if lab & 2 != 0 {
                    v.push(NOP);
                    lab += 2;
                }
                let disp = (lab - ((mova_at + 4) & !3)) >> 2;
                let mova_idx = usize::from(base & 2 != 0);
                v[mova_idx] = 0xC700 | disp as u16;
                v
            }
            Item::Loop { n, body } => {
                let mut v = vec![0xE600 | u16::from(*n)];
                v.extend(body);
                v.push(0x4610); // DT R6
                let bf_at = base + 2 * v.len() as u32;
                let target = base + 2;
                let d = (target.wrapping_sub(bf_at + 4) as i32) >> 1;
                v.push(0x8B00 | (d as u16 & 0xFF));
                v
            }
            Item::Literal { value, words, .. } => {
                // [pad] MOV.L @(d,PC),R0; BRA over; NOP; [pad]; .long; over: words
                let mut v = Vec::new();
                let mut a = base;
                if a & 2 == 0 {
                    // Place MOV.L at 4n+2 so the pool after BRA/NOP is aligned.
                    v.push(NOP);
                    a += 2;
                }
                let movl_at = a;
                // pool at movl_at + 6 (aligned since movl_at = 4n+2)
                let pool = movl_at + 6;
                let disp = (pool - ((movl_at + 4) & !3)) >> 2;
                v.push(0xD000 | disp as u16);
                let over = pool + 4;
                v.push(bra(movl_at + 2, over));
                v.push(NOP);
                v.push((value >> 16) as u16);
                v.push(*value as u16);
                v.extend(words);
                v
            }
            Item::PeerWrite { wait } => {
                // [pad] MOV.L @(d,PC),R0 (mailbox); MOV.L @(d,PC),R1
                // (20000000); BRA over; NOP; [pad] .long; .long; over:
                let mut v = Vec::new();
                let mut a = base;
                if a & 2 != 0 {
                    v.push(NOP);
                    a += 2;
                }
                // MOV.L at a (4n), a+2; BRA a+4; NOP a+6; pool a+8, a+12.
                let pool = a + 8;
                let d0 = (pool - ((a + 4) & !3)) >> 2;
                let d1 = (pool + 4 - ((a + 6) & !3)) >> 2;
                v.push(0xD000 | d0 as u16);
                v.push(0xD100 | d1 as u16);
                v.push(bra(a + 4, pool + 8));
                v.push(NOP);
                v.extend([(MAILBOX >> 16) as u16, MAILBOX as u16, 0x2000, 0x0000]);
                v.extend([
                    0x6282,                    // MOV.L @R8,R2   cache the line
                    0x2082,                    // MOV.L R8,@R0   mailbox: peer writes @R8
                    0xE600 | u16::from(*wait), // MOV #wait,R6
                    0x4610,                    // L: DT R6
                    0x8BFD,                    // BF L
                    0x6382,                    // MOV.L @R8,R3   cached: the old value
                    0x218B,                    // OR R8,R1       cache-through alias
                    0x6412,                    // MOV.L @R1,R4   the peer's value
                ]);
                v
            }
            Item::FrtCompare { ocr, pad } => {
                // MOV.W @(3,PC),R1; MOV.W @(3,PC),R2; MOV.W @(3,PC),R0;
                // BRA over; NOP; .word FE10, FE60, 0A00; over:
                let mut v = vec![0x9103, 0x9203, 0x9003, 0xA003, NOP, 0xFE10, 0xFE60, 0x0A00];
                v.extend([
                    0x2201,                         // MOV.W R0,@R2       IPRB: FRT level 10
                    0xE000 | u16::from(FRT_VECTOR), // MOV #vec,R0
                    0x8123,                         // MOV.W R0,@(6,R2)   VCRC: compare vector
                    0xE001,                         // MOV #1,R0
                    0x8011,                         // MOV.B R0,@(1,R1)   FTCSR: CCLRA
                    0xE000,                         // MOV #0,R0
                    0x8016,                         // MOV.B R0,@(6,R1)   TCR: φ/8
                    0x8017,                         // MOV.B R0,@(7,R1)   TOCR: OCRA selected
                    0x8014,                         // MOV.B R0,@(4,R1)   OCRA high (temp)
                    0xE000 | u16::from(*ocr),       // MOV #ocr,R0
                    0x8015,                         // MOV.B R0,@(5,R1)   OCRA = ocr
                    0xE009,                         // MOV #9,R0
                    0x8010,                         // MOV.B R0,@(0,R1)   TIER: OCIAE
                    0xE000,                         // MOV #0,R0
                    0x8012,                         // MOV.B R0,@(2,R1)   FRC high (temp)
                    0x8013,                         // MOV.B R0,@(3,R1)   FRC = 0: the count starts
                ]);
                v.extend(std::iter::repeat_n(NOP, usize::from(*pad)));
                v.extend([
                    0x63E3, // MOV R14,R3
                    0x4308, // SHLL2 R3
                    0x4300, // SHLL R3
                    0x4309, // SHLR2 R3
                    0x4301, // SHLR R3         cacheable alias of R14
                    0x6432, // MOV.L @R3,R4    miss: line fill
                ]);
                // Room for the entry before the program ends. The match
                // is signalled when FRC leaves OCRA (H §11.4.6) and the
                // request reaches ID 2 states later (H table 5.8): up to
                // 13 count periods of φ/8 after the FRC write ends. A
                // bounded wait loop covers that without padding the
                // instruction count: MOV #32,R6; L: DT R6; BF L.
                v.extend([0xE620, 0x4610, 0x8BFD, NOP, NOP, NOP, NOP]);
                v
            }
            Item::SelfModify { new_op, ahead } => {
                // [pad] MOVA L,R0; MOV #new,R1; MOV.W R1,@R0; nops...; L: CLRT
                let mut v = Vec::new();
                let mut a = base;
                if a & 2 != 0 {
                    v.push(NOP);
                    a += 2;
                }
                let mova_at = a;
                v.push(0);
                v.push(0xE100 | u16::from(*new_op));
                v.push(0x2011); // MOV.W R1,@R0
                v.extend(std::iter::repeat_n(NOP, usize::from(*ahead)));
                let mut lab = base + 2 * v.len() as u32;
                if lab & 2 != 0 {
                    v.push(NOP);
                    lab += 2;
                }
                let disp = (lab - ((mova_at + 4) & !3)) >> 2;
                let idx = usize::from(base & 2 != 0);
                v[idx] = 0xC700 | disp as u16;
                v.push(0x0008); // CLRT, possibly rewritten before it runs
                v
            }
        }
    }

    fn braf_form(base: u32, slot: u16, fill: &[u16]) -> Vec<u16> {
        // MOV #off,R1; BRAF R1; slot; fill; L:
        let br_at = base + 2;
        let lab = br_at + 4 + 2 * fill.len() as u32;
        let off = lab - (br_at + 4);
        let mut v = vec![0xE100 | off as u16, 0x0123, slot];
        v.extend(fill);
        v
    }
}

/// Instructions safe anywhere, on R1–R7 (and R0 as scratch).
fn alu(r: &mut Rng) -> u16 {
    let n = 1 + r.below(7) as u16;
    let m = r.below(8) as u16;
    let nm = (n << 8) | (m << 4);
    match r.below(44) {
        0 => 0x300C | nm,                               // ADD
        1 => 0x7000 | (n << 8) | (r.below(256) as u16), // ADD #imm
        2 => 0x3008 | nm,                               // SUB
        3 => 0x300E | nm,                               // ADDC
        4 => 0x300A | nm,                               // SUBC
        5 => 0x300F | nm,                               // ADDV
        6 => 0x300B | nm,                               // SUBV
        7 => 0x600B | nm,                               // NEG
        8 => 0x600A | nm,                               // NEGC
        9 => 0x2009 | nm,                               // AND
        10 => 0x200B | nm,                              // OR
        11 => 0x200A | nm,                              // XOR
        12 => 0x6007 | nm,                              // NOT
        13 => 0x2008 | nm,                              // TST
        14 => [0x3000, 0x3002, 0x3003, 0x3006, 0x3007][r.below(5) as usize] | nm,
        15 => 0x200C | nm,       // CMP/STR
        16 => 0x4011 | (n << 8), // CMP/PZ
        17 => 0x4015 | (n << 8), // CMP/PL
        18 => [0x600C, 0x600D, 0x600E, 0x600F][r.below(4) as usize] | nm,
        19 => 0x6008 | nm, // SWAP.B
        20 => 0x6009 | nm, // SWAP.W
        21 => 0x200D | nm, // XTRCT
        22 => [0x4000, 0x4001, 0x4020, 0x4021][r.below(4) as usize] | (n << 8),
        23 => [0x4004, 0x4005, 0x4024, 0x4025][r.below(4) as usize] | (n << 8),
        24 => [0x4008, 0x4009, 0x4018, 0x4019, 0x4028, 0x4029][r.below(6) as usize] | (n << 8),
        25 => 0x2007 | nm,                               // DIV0S
        26 => 0x0019,                                    // DIV0U
        27 | 28 => 0x3004 | nm,                          // DIV1
        29 => 0x0029 | (n << 8),                         // MOVT
        30 => 0x0008,                                    // CLRT
        31 => 0x0018,                                    // SETT
        32 => 0xE000 | (n << 8) | (r.below(256) as u16), // MOV #imm
        33 => 0x6003 | nm,                               // MOV Rm,Rn
        34 => 0x8800 | (r.below(256) as u16),            // CMP/EQ #imm,R0
        35 => 0xC800 | (r.below(256) as u16),            // TST #imm,R0
        36 => [0xC900, 0xCA00, 0xCB00][r.below(3) as usize] | (r.below(256) as u16),
        37 => 0x4010 | (n << 8), // DT
        38 => NOP,
        39 => 0x0028,                                    // CLRMAC
        40 => 0x200E | nm,                               // MULU.W
        41 => 0x200F | nm,                               // MULS.W
        42 => 0x0007 | nm,                               // MUL.L
        _ => [0x3005, 0x300D][r.below(2) as usize] | nm, // DMULU/DMULS
    }
}

/// A data load or store with an aligned, in-window address.
fn mem_op(r: &mut Rng) -> u16 {
    let d = 1 + r.below(7) as u16; // data register R1-R7
    match r.below(20) {
        // MOV.x @Rp,Rd / Rd,@Rp with Rp by size
        0 => 0x6002 | (d << 8) | (8 << 4),  // MOV.L @R8,Rd
        1 => 0x2002 | (8 << 8) | (d << 4),  // MOV.L Rd,@R8
        2 => 0x6001 | (d << 8) | (9 << 4),  // MOV.W @R9,Rd
        3 => 0x2001 | (9 << 8) | (d << 4),  // MOV.W Rd,@R9
        4 => 0x6000 | (d << 8) | (10 << 4), // MOV.B @R10,Rd
        5 => 0x2000 | (10 << 8) | (d << 4), // MOV.B Rd,@R10
        6 => 0x6006 | (d << 8) | (8 << 4),  // MOV.L @R8+,Rd
        7 => 0x2006 | (8 << 8) | (d << 4),  // MOV.L Rd,@-R8
        8 => 0x6005 | (d << 8) | (9 << 4),  // MOV.W @R9+,Rd
        9 => 0x2004 | (10 << 8) | (d << 4), // MOV.B Rd,@-R10
        10 => 0x5000 | (d << 8) | (8 << 4) | (r.below(16) as u16), // MOV.L @(d,R8),Rd
        11 => 0x1000 | (8 << 8) | (d << 4) | (r.below(16) as u16), // MOV.L Rd,@(d,R8)
        12 => 0x8500 | (9 << 4) | (r.below(16) as u16), // MOV.W @(d,R9),R0
        13 => 0x8000 | (10 << 4) | (r.below(16) as u16), // MOV.B R0,@(d,R10)
        14 => 0xC600 | (r.below(64) as u16), // MOV.L @(d,GBR),R0
        15 => 0xC100 | (r.below(128) as u16), // MOV.W R0,@(d,GBR)
        16 => 0x6002 | (d << 8) | (14 << 4), // MOV.L @R14,Rd (cache-through)
        17 => 0x2002 | (14 << 8) | (d << 4), // MOV.L Rd,@R14 (cache-through)
        18 => 0x9000 | (d << 8) | (r.below(256) as u16), // MOV.W @(d,PC),Rd
        _ => 0xC700 | (r.below(256) as u16), // MOVA
    }
}

/// An instruction safe in a delay slot.
fn slot_op(r: &mut Rng) -> u16 {
    if r.pct(50) { alu(r) } else { mem_op(r) }
}

fn fill(r: &mut Rng, max: u32) -> Vec<u16> {
    (0..r.below(max + 1)).map(|_| alu(r)).collect()
}

fn item(r: &mut Rng) -> Item {
    match r.below(104) {
        100 | 101 => {
            return Item::PeerWrite {
                wait: 8 + r.below(4) as u8,
            };
        }
        102 | 103 => {
            return Item::FrtCompare {
                ocr: 1 + r.below(12) as u8,
                pad: r.below(13) as u8,
            };
        }
        _ => {}
    }
    match r.below(100) {
        0..=29 => Item::Words(vec![alu(r)], "alu"),
        30..=49 => Item::Words(vec![mem_op(r)], "mem"),
        50..=53 => {
            // Indexed: MOV #k,R0; MOV.x @(R0,Rp),Rd or store.
            let k = (r.below(16) * 4) as u16;
            let d = 1 + r.below(7) as u16;
            let op = match r.below(4) {
                0 => 0x000E | (d << 8) | (8 << 4),
                1 => 0x0006 | (8 << 8) | (d << 4),
                2 => 0x000D | (d << 8) | (9 << 4),
                _ => 0x0004 | (10 << 8) | (d << 4),
            };
            Item::Words(vec![0xE000 | k, op], "indexed")
        }
        54..=56 => {
            let k = r.below(64) as u16;
            let op = [0xCC00, 0xCD00, 0xCE00, 0xCF00][r.below(4) as usize] | (r.below(256) as u16);
            Item::Words(vec![0xE000 | k, op], "mem-logic")
        }
        57 => Item::Words(vec![0x4A1B], "tas"), // TAS.B @R10
        58..=60 => Item::Words(vec![0x0CBF], "mac.l"), // MAC.L @R11+,@R12+
        61..=62 => Item::Words(vec![0x4DDF], "mac.w"), // MAC.W @R13+,@R13+
        63..=64 => {
            let d = 1 + r.below(7) as u16;
            let op = [0x000A, 0x001A, 0x400A, 0x401A][r.below(4) as usize] | (d << 8);
            Item::Words(vec![op], "mac-transfer")
        }
        65 => Item::Words(vec![0x4F12, 0x4F16], "sts.l/lds.l macl"),
        66 => Item::Words(vec![0x4F03, 0x4F07], "stc.l/ldc.l sr"),
        67 => Item::Words(vec![0x4F22, 0x4F26], "sts.l/lds.l pr"),
        68 => Item::Words(vec![0x0112, 0x411E], "stc/ldc gbr"),
        69..=72 => Item::CondBranch {
            bt: r.pct(50),
            fill: fill(r, 3),
        },
        73..=76 => Item::CondDelayed {
            bt: r.pct(50),
            slot: slot_op(r),
            fill: fill(r, 3),
        },
        77..=79 => Item::Bra {
            slot: slot_op(r),
            fill: fill(r, 3),
        },
        80..=81 => Item::Bsr {
            slot: slot_op(r),
            body: fill(r, 3),
            rts_slot: slot_op(r),
        },
        82..=84 => Item::Indirect {
            kind: u8::from(!r.pct(50)),
            slot: slot_op(r),
            fill: fill(r, 2),
        },
        85..=87 => Item::Loop {
            n: 1 + r.below(3) as u8,
            body: (0..=r.below(3))
                .map(|_| {
                    // body must not touch R6
                    loop {
                        let w = alu(r);
                        let n = (w >> 8) & 0xF;
                        let m = (w >> 4) & 0xF;
                        if n != 6 && m != 6 {
                            break w;
                        }
                    }
                })
                .collect(),
        },
        88 => Item::Words(vec![0xC320], "trapa"),
        89 => Item::Words(vec![0xFFFF], "illegal"),
        90 => Item::Words(vec![0xA000, 0xA000], "slot-illegal"), // BRA; slot BRA
        91..=92 => Item::Literal {
            // Associative purge of a data line.
            value: 0x4000_0000 | (DATA + (r.below(DATA_LEN / 16) * 16)),
            words: vec![0x2012], // MOV.L R1,@R0
            what: "purge",
        },
        93..=94 => Item::SelfModify {
            new_op: [0x18, 0x09, 0x19][r.below(3) as usize],
            ahead: r.below(6) as u8,
        },
        95 => Item::Words(vec![0x0CBF, 0x011A], "mac.l+sts"),
        96 => Item::Words(vec![0x4DDF, 0x4DDF], "mac.w pair"),
        97 => Item::Words(vec![0x6182, 0x321C], "load-use source"), // MOV.L @R8,R1; ADD R1,R2
        _ => Item::Words(vec![0x6182, 0x6123], "load-use destination"), // ...; MOV R2,R1
    }
}

/// Generate one program.
#[must_use]
pub fn generate(seed: u64, max_items: u32) -> Program {
    let mut r = Rng::new(seed);
    let n = 1 + r.below(max_items);
    let items: Vec<Item> = (0..n).map(|_| item(&mut r)).collect();
    let mut regs = [0u32; 15];
    for x in regs.iter_mut().take(8) {
        *x = r.bits() as u32;
    }
    regs[0] = DATA + r.below(16) * 4; // R0 harmless pointer-ish
    regs[8] = DATA + 0x400 + r.below(64) * 4;
    regs[9] = DATA + 0x800 + r.below(64) * 2;
    regs[10] = DATA + 0xA00 + r.below(64);
    regs[11] = DATA + 0xC00 + r.below(32) * 4;
    regs[12] = DATA + 0xD00 + r.below(32) * 4;
    regs[13] = DATA + 0xE00 + r.below(32) * 2;
    regs[14] = 0x2000_0000 | (DATA + 0x300 + r.below(32) * 4);
    let sr = r.below(2) | (r.below(2) << 8) | (r.below(2) << 9) | if r.pct(15) { 2 } else { 0 };
    let frt = items.iter().any(|i| matches!(i, Item::FrtCompare { .. }));
    let irl = if r.pct(40) && !frt {
        Some((
            u64::from(r.below(400)),
            [6u8, 8, 10, 12, 14][r.below(5) as usize],
        ))
    } else {
        None
    };
    let costs = Costs {
        read: 2 + r.below(5),
        write: 2 + r.below(3),
        boot: 3,
    };
    let data = (0..DATA_LEN).map(|_| r.below(256) as u8).collect();
    let peer_delay = 1 + u64::from(r.below(16));
    Program {
        seed,
        items,
        regs,
        sr,
        gbr: DATA,
        mach: r.bits() as u32,
        macl: r.bits() as u32,
        pr: BODY,
        irl,
        costs,
        data,
        peer_delay,
    }
}

impl Program {
    /// Lay the program out in memory.
    #[must_use]
    pub fn assemble(&self) -> Image {
        let mut code: Vec<u16> = Vec::new();
        for it in &self.items {
            let base = BODY + 2 * code.len() as u32;
            code.extend(it.emit(base));
        }
        let end = BODY + 2 * code.len() as u32;
        code.extend([0xAFFE, NOP]); // END: BRA END; NOP
        code.extend([NOP; 8]);
        // Handlers.
        let h_illegal = HANDLERS;
        // Stacked PC += 2, preserving R0: MOV.L R0,@-R15; MOV.L @(4,R15),R0;
        // ADD #2,R0; MOV.L R0,@(4,R15); MOV.L @R15+,R0; RTE; NOP.
        let illegal = [0x2F06u16, 0x50F1, 0x7002, 0x1F01, 0x60F6, 0x002B, NOP];
        let h_plain = HANDLERS + 0x40;
        let plain = [0x002Bu16, NOP]; // RTE; NOP
        // FRT compare: TIER = 01 (interrupt off), read FTCSR, write 01
        // (clears the flags read as 1, keeps CCLRA).
        let h_frt = HANDLERS + 0x80;
        let frt = [
            0x2F06u16, // MOV.L R0,@-R15
            0x2F16,    // MOV.L R1,@-R15
            0x9108,    // MOV.W @(8,PC),R1  FFFFFE10
            0xE001,    // MOV #1,R0
            0x2100,    // MOV.B R0,@R1      TIER
            0x8411,    // MOV.B @(1,R1),R0  FTCSR
            0xE001,    // MOV #1,R0
            0x8011,    // MOV.B R0,@(1,R1)  FTCSR
            0x61F6,    // MOV.L @R15+,R1
            0x60F6,    // MOV.L @R15+,R0
            0x002B,    // RTE
            NOP, 0xFE10,
        ];
        let mut vectors = vec![0u8; 0x200];
        let mut setv =
            |v: usize, a: u32| vectors[4 * v..4 * v + 4].copy_from_slice(&a.to_be_bytes());
        setv(4, h_illegal);
        setv(6, h_plain);
        setv(32, h_plain);
        for v in 64..72 {
            setv(v, h_plain);
        }
        setv(usize::from(FRT_VECTOR), h_frt);
        let mut reset = Vec::new();
        reset.extend(BODY.to_be_bytes());
        reset.extend(STACK.to_be_bytes());
        Image {
            segments: vec![
                (RESET, reset),
                (BODY, words_to_bytes(&code)),
                (h_illegal, words_to_bytes(&illegal)),
                (h_plain, words_to_bytes(&plain)),
                (h_frt, words_to_bytes(&frt)),
                (VBR, vectors),
                (DATA, self.data.clone()),
            ],
            end,
        }
    }

    /// Human-readable listing of the body.
    #[must_use]
    pub fn listing(&self) -> String {
        let mut out = String::new();
        let mut addr = BODY;
        for it in &self.items {
            let w = it.emit(addr);
            let _ = write!(out, "{addr:08X}:");
            for x in &w {
                let _ = write!(out, " {x:04X}");
            }
            let _ = writeln!(out, "    ; {}", describe(it));
            addr += 2 * w.len() as u32;
        }
        out
    }
}

fn describe(it: &Item) -> String {
    match it {
        Item::Words(_, what) => (*what).to_string(),
        Item::CondBranch { bt, fill } => {
            format!("{} over {}", if *bt { "BT" } else { "BF" }, fill.len())
        }
        Item::CondDelayed { bt, fill, .. } => {
            format!(
                "{} with slot over {}",
                if *bt { "BT/S" } else { "BF/S" },
                fill.len()
            )
        }
        Item::Bra { fill, .. } => format!("BRA with slot over {}", fill.len()),
        Item::Bsr { body, .. } => format!("BSR to inline sub of {}", body.len()),
        Item::Indirect { kind, .. } => (if *kind == 0 { "JMP @R0" } else { "BRAF R1" }).to_string(),
        Item::Loop { n, body } => format!("loop {n}x of {}", body.len()),
        Item::Literal { what, .. } => (*what).to_string(),
        Item::SelfModify { ahead, .. } => format!("self-modify {ahead} ahead"),
        Item::PeerWrite { wait } => format!("peer writes the cached line at R8, wait {wait}"),
        Item::FrtCompare { ocr, pad } => format!("FRT compare A = {ocr}, {pad} NOPs, then a miss"),
    }
}
