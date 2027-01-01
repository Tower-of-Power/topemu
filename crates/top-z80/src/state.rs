// SPDX-License-Identifier: MPL-2.0
//! # Z80 state: reset, power-on, latches and silicon variants
//!
//! Spec sections 1.1 (latches), 1.2 and the D-3 board table from section
//! 20. The register model itself is in the crate header (`lib.rs`).
//! Internal latches that are part of the observable state (a cycle-exact core
//! must carry them, and the single-step harness must compare them):
//!
//! | Latch | Meaning | Set/cleared by |
//! |---|---|---|
//! | `IFF1` | Maskable-interrupt enable as seen by the interrupt logic. | §7. |
//! | `IFF2` | Saved copy used by `RETN`/`RETI` and read back (into `PF`) by `LD A,I` / `LD A,R`. | §7. |
//! | `IM` | Interrupt mode 0, 1 or 2. | `IM 0/1/2` (`ED 46/4E/66/6E`, `ED 56/76`, `ED 5E/7E`); reset → 0. |
//! | `Q` | "The previous instruction modified the flag register." Gates the `SCF`/`CCF` undocumented flag rule (§3.3). In the SST/z80 vector format `q` is an **8-bit** latch: it holds the `F` byte the previous instruction wrote, or `0` if it wrote none (verified: `q ∈ {0,F}` in every sampled initial/final state). A core may carry `Q` as one boolean bit; the two forms are equivalent for all `SCF`/`CCF` outcomes (§3.3 gives the mapping). | Set when an instruction modifies flags, to the `F` byte it wrote. Cleared when an instruction does not modify flags. A `DD` or `FD` opcode fetch is that previous instruction for this latch and does not modify flags, so it clears `Q` before `SCF`/`CCF` (§3.3, §5.4). `POP AF` loads `F` and does **not** set `Q`. `SCF` and `CCF` do set `Q`. |
//! | `P` | "The previous instruction was `LD A,I` or `LD A,R`." On NMOS silicon, if an interrupt is accepted while `P` is set, the `PF` bit copied from `IFF2` is forcibly cleared (§3.5). CMOS silicon does not have this glitch. | Set by `LD A,I`/`LD A,R`, cleared otherwise. |
//! | EI-delay | "An `EI` has just executed." Maskable interrupts are not accepted until after the *next* instruction completes (§7.3). | Set by `EI`; consumed after one further instruction. |
//! | HALT latch | CPU is in the halt state, executing dummy M1 cycles (§7.4). | Set by `HALT`, cleared by an accepted interrupt or by reset. |
//! | Prefix state | Which of `HL`/`IX`/`IY` the current instruction's `HL`-operand means. | Set by each `DD` (`IX`) / `FD` (`IY`) byte — the last prefix byte wins — and consumed by the instruction that follows; it does not survive an interrupt (§5.4). |
//!
//! Register encoding and condition meanings are in the crate header (`lib.rs`, section 1.1).
//!
//! ### 1.2 Reset and power-on state
//!
//! `/RESET` is active low. Zilog's databooks require it low for at least three
//! clock periods. That figure is a guarantee for an asynchronous pin that can
//! miss setup for almost a whole clock, not a counter that ignores a shorter
//! pulse \[A-01]. A pulse shorter than 3 T-states resets the CPU when it meets
//! the Z80A setup and hold on a rising `CLK` edge (NMOS 60 ns / 0 ns, CMOS
//! 60 ns / 10 ns). A pulse that misses both does nothing. Which reset results
//! depends on which rising edges see `/RESET` low (Tony Brewer, *Z80 Special
//! Reset*, tests by Dave Stevenson on a modified MTX Plus+, Zilog / Mostek /
//! SGS, NMOS and CMOS, 2014, revised through 2025,
//! <https://github.com/redcode/Z80/wiki/Z80-Special-Reset>; the function is
//! U.S. patent 4,486,827). NEC was not in that set.
//!
//! **Normal reset.** `/RESET` low at any rising `CLK` edge other than M1T2
//! alone, including any 2 T-state pulse that meets setup and hold, is a normal
//! reset. It does the following and nothing else:
//!
//! - `PC ← 0`, `I ← 0`, `R ← 0` (all 8 bits), `IFF1 ← 0`, `IFF2 ← 0`, IM ← 0,
//!   `Q` cleared.
//! - HALT latch cleared, EI-delay cleared, prefix state cleared.
//! - Address and data buses go high-impedance and control outputs inactive
//!   while `/RESET` is held.
//! - All other registers (`AF, BC, DE, HL, IX, IY, SP`, the shadows) are not
//!   altered. `WZ` after a normal reset: MAME-lineage sets `WZ ← PC` (= 0);
//!   ares `reset()` sets `WZ ← 0` as well. Treat `WZ = 0` after a normal reset
//!   as part of the model.
//!
//! On the Mega Drive the 68000 drives `/RESET` through `$A11200` and holds it
//! for many T-states (§13). That pulse is a normal reset. It cannot be a
//! special reset.
//!
//! **Special reset.** `/RESET` low at the rising edge of M1T2 and not at the
//! rising edge before it or after it clears `PC` only. The instruction in
//! which the pulse falls completes, including its memory writes. The next
//! opcode is fetched and ignored, and `PC` is zeroed during M1T1 of that
//! dummy fetch. `I`, `R`, `IFF1`, `IFF2` and `IM` stay as they were. No
//! return address is pushed. A run of special-reset pulses fetches and
//! ignores opcodes until the run ends; the instruction at address 0 runs
//! after the run. The same acceptance applies in the first or second M1 of a
//! prefixed instruction (`CB` was tested; `DD`, `ED` and `FD` are the same
//! mechanism). Confidence: `hw-measured` on the CPUs in that MTX fixture,
//! `official` for the patent's "PC only" function.
//!
//! Special reset during `HALT` is a measured bug on those same CPUs. While
//! `/HALT` is low, `PC` was not incremented, so the opcode after `HALT` runs
//! before the dummy fetch, and a multi-byte instruction at that address is
//! fetched from the wrong PC (the article's `LD (nn),A` wrote `A` to `$0032`
//! instead of `$8000`). A special reset during the `HALT` opcode fetch itself,
//! while `/HALT` is still high, increments `PC` normally and then does the
//! dummy fetch. A core that models the pin must implement this. The Mega Drive
//! reset pin does not produce it.
//!
//! **Reset across a write that has already started.** Special reset lets the
//! current instruction finish, so its writes land. A normal reset sampled
//! after `/WR` or `/IORQ` of the current instruction has already been asserted
//! is not covered by those tests, nor by Zilog's pin description. Whether
//! that byte is written, and which of the instruction's register updates
//! survive, is [U-0240].
//! The scheduler placeholder in ADR-0002 §4.3 (apply the effect, discard the
//! master's architectural result, keep the occupancy) is not a measurement;
//! [U-0123]
//! remains the cross-CPU form of the same gap.
//!
//! Power-on (as distinct from RESET): measured on real silicon by Matt et al.
//! and reported by Sean Young §2.4 — `AF` and `SP` power up as `$FFFF`, and
//! every other register is undefined (value depends on chip and on how long
//! power was off) \[A-02]. Emulator practice diverges:
//!
//! | Core | Power-on model |
//! |---|---|
//! | ares `Z80::power()` | `AF=$FFFF`; `BC,DE,HL` and shadows `=$0000`; `IX,IY,IR,WZ=$0000`; `SP=$FFFF`; PC=0; IFF/IM/Q/P/EI/HALT=0 (at `1875ec6:ares/component/processor/z80/z80.cpp:20-41`). |
//! | jgenesis `Registers::new()` | Every byte register and `IX,IY,SP` = `$FF`/`$FFFF`; PC=0; IFF=0; IM 0 (at `c00da91:cpu/z80-emu/src/core.rs:88-121`). |
//! | GPGX (MAME lineage) | Reset leaves most registers untouched (context zeroed at init); `z80_reset()` sets only PC, I, R, IM, IFF1/2, HALT, `WZ` (at `2499cd3:core/z80/z80.c:3402-3414`). |
//!
//! **Spec decision.** Because Mega Drive software never observes a bare
//! power-on Z80 (the 68000 holds the Z80 in reset, loads its RAM, and only
//! then releases it, §13; sound drivers set their own `SP`), the implementable
//! contract is the *reset* state above, plus this deterministic power-on fill,
//! chosen to match the only hardware measurement available: `AF=$FFFF`,
//! `SP=$FFFF`, all other registers `$0000` except that an implementation may
//! instead fill them with `$FF` bytes provided it does so consistently and
//! documents the choice — software that reads uninitialised registers is
//! already broken on hardware, where the values are not stable either.
//! Confidence: `hw-measured` for `AF/SP=$FFFF` at power-on; `unknown` for the
//! rest ([U-0098]; low impact).
//!
//! The MD-specific reset wiring (who asserts RESET, for how long, and what
//! else it resets) is in §13.
//!
//! - **D-3 Which Z80 silicon is in which MD board.** Console5's board
//!   photos (`TechWiki`, retrieved 2026-11-30) name a discrete Z80 on these
//!   revisions. `Z08400` is Zilog's NMOS series and `Z84C00` is the CMOS
//!   series (Zilog Z8400/Z84C00 product specification; cpu-world lists
//!   `Z0840004PSC` as NMOS).
//!
//!   | Board | Reference | Listed CPU |
//!   |---|---|---|
//!   | MD1 USA VA2 | IC BD M5 USA VA2, IC6 | `Z0840004PSC` (Zilog NMOS, 4 MHz) |
//!   | MD1 USA VA3 | 837-7071, IC6 | `Z0840004PSC` |
//!   | MD1 USA VA6 | 315-5483, IC6 | `Z08400044PSC` |
//!   | MD1 USA VA7 | 171-6217-11, IC4 | `Z08400044PSC` |
//!   | MD2 VA1.8 USA, VA1.8 PAL, VA2.3 USA, VA3 | IC4 | `Z84C0006FEC` (Zilog CMOS, 6 MHz) |
//!   | Nomad main | 837-11864, IC5 | `Z84C0006FEC` |
//!
//!   `Z08400044PSC` is the string printed for VA6 and VA7. The catalog
//!   4 MHz NMOS DIP is `Z0840004PSC`. The extra digit is not a second part
//!   I could resolve; both strings are in the Z08400 family, not Z84C00.
//!   Nuked-MD's NMOS target for an FC1004-era board (about MD1 VA7) matches
//!   that family. CMOS versus NMOS still changes A-10 (the `LD A,I`/`LD A,R`
//!   PF glitch) and A-13 (`OUT (C),0`). Pattern A (§3.3) is the SCF/CCF
//!   rule for both Zilog processes (D-1).
//!
//!   Not on those Mega Drive lists: NEC `D780C-1`, which Console5 records
//!   on Master System board 837-6067 IC1. Later all-in-one parts (Yamaha
//!   FJ3002 `315-5960` on MD2 VA4, `FQ8007` `315-6123`) contain a Z80 whose
//!   maker is not on the photo lists. A secondary note of Sega's MD2
//!   service manual, via a repair wiki, names Toshiba `TMPZ84C00AU-6` and
//!   NEC `μPD9033GB` (Sega `315-5676`) as alternate IC4 parts on some PAL
//!   and RGB boards. That manual was not opened for this spec, and
//!   `μPD9033` is not a `μPD780`, so it does not inherit the D780C SCF
//!   rule. Those gaps stay in U-0094. *Mandate:* pattern A and the NMOS
//!   A-10/A-13 defaults on the Z08400 boards; pattern A and the CMOS
//!   A-10/A-13 defaults on the Z84C0006FEC boards. Do not model an NEC
//!   D780C on a Mega Drive from the SMS part. → N-01.
//!
//! [U-0098]: archived source
//! [U-0123]: archived source
//! [U-0240]: archived source
use core::num::NonZeroU32;

use top_bus::{AsyncIn, CycleReq, CycleStatus, MasterId, Received, Sampled};
use top_state::{MemBlock, StateError, Stateful, pod_enum, pod_struct};
use top_time::DomainId;

use crate::{Cond, ENTRIES, MICRO_OPS, Segment, Space};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Silicon {
    /// Baseline Zilog NMOS behavior.
    Nmos,
    Cmos,
    /// Reported NEC NMOS SCF/CCF variant (crates/top-z80/src/alu.rs §3.3 and D-1).
    NecNmos,
}

/// Identity and wiring supplied by the composition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Z80Config {
    pub master: MasterId,
    pub domain: DomainId,
    /// Board-local ticks per T-state. The bus and receivers use this same
    /// period, including on the independent PAL SC-3000 grid.
    pub period: NonZeroU32,
    pub silicon: Silicon,
    /// Enable when HALT reads in $0000–$3FFF have no effects or added
    /// clocks and the composition does not need to observe the dummy reads.
    pub private_ram_halt: bool,
}

/// Active-low pins are normalized by the composition: nonzero means asserted.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Z80Inputs {
    pub busreq: Received,
    pub int: Received,
    pub nmi: Received,
    pub reset: AsyncIn,
}

pod_struct!(Z80Inputs {
    1 => busreq: Received, 2 => int: Received, 3 => nmi: Received, 4 => reset: AsyncIn,
});

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct SampleInputs {
    pub busreq: Received,
    pub int: Received,
    pub nmi: Received,
}

pod_struct!(SampleInputs { 1 => busreq: Received, 2 => int: Received, 3 => nmi: Received });

impl Z80Inputs {
    pub(crate) const fn sampled(self) -> SampleInputs {
        SampleInputs {
            busreq: self.busreq,
            int: self.int,
            nmi: self.nmi,
        }
    }
}

/// One register a debugger poke may name (§4.2). `Wz`, `Q`, `Ei` and `P`
/// are named only so they can be refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugRegister {
    A,
    F,
    Bc,
    De,
    Hl,
    AfAlt,
    BcAlt,
    DeAlt,
    HlAlt,
    Ix,
    Iy,
    Sp,
    Pc,
    I,
    R,
    Im,
    Iff1,
    Iff2,
    Wz,
    Q,
    Ei,
    P,
}

/// Why `Z80::debug_validate_registers` refused a poke batch (§4.2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugPokeError {
    /// Non-boundary cut, active/owed instruction, `busack`, pending
    /// special reset, or PC at `HaltSample` / halted `Boundary`.
    Unavailable,
    /// Direct poke to an internal latch.
    Refused,
    /// `IM > 2`.
    InvalidTarget,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent hardware latches.
pub struct Registers {
    pub a: u8,
    pub f: u8,
    pub bc: u16,
    pub de: u16,
    pub hl: u16,
    pub af_alt: u16,
    pub bc_alt: u16,
    pub de_alt: u16,
    pub hl_alt: u16,
    pub ix: u16,
    pub iy: u16,
    pub pc: u16,
    pub sp: u16,
    pub wz: u16,
    pub i: u8,
    pub r: u8,
    pub iff1: bool,
    pub iff2: bool,
    pub im: u8,
    pub ei: bool,
    pub p: bool,
    pub q: u8,
}

impl Registers {
    #[must_use]
    pub const fn sample(&self) -> top_bus::observe::RegisterSample {
        top_bus::observe::RegisterSample::Z80(top_bus::observe::Z80Sample {
            pairs: [
                u16::from_be_bytes([self.a, self.f]),
                self.bc,
                self.de,
                self.hl,
            ],
            alternate: [self.af_alt, self.bc_alt, self.de_alt, self.hl_alt],
            ix: self.ix,
            iy: self.iy,
            pc: self.pc,
            sp: self.sp,
            i: self.i,
            r: self.r,
            iff1: self.iff1,
            iff2: self.iff2,
            im: self.im,
        })
    }

    /// The deterministic power-on fill of crates/top-z80/src/state.rs §1.2.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            a: 0xff,
            f: 0xff,
            bc: 0,
            de: 0,
            hl: 0,
            af_alt: 0,
            bc_alt: 0,
            de_alt: 0,
            hl_alt: 0,
            ix: 0,
            iy: 0,
            pc: 0,
            sp: 0xffff,
            wz: 0,
            i: 0,
            r: 0,
            iff1: false,
            iff2: false,
            im: 0,
            ei: false,
            p: false,
            q: 0,
        }
    }
}

pod_struct!(Registers {
    1 => a: u8, 2 => f: u8, 3 => bc: u16, 4 => de: u16, 5 => hl: u16,
    6 => af_alt: u16, 7 => bc_alt: u16, 8 => de_alt: u16, 9 => hl_alt: u16,
    10 => ix: u16, 11 => iy: u16, 12 => pc: u16, 13 => sp: u16, 14 => wz: u16,
    15 => i: u8, 16 => r: u8, 17 => iff1: bool, 18 => iff2: bool, 19 => im: u8 => 0..3,
    20 => ei: bool, 21 => p: bool, 22 => q: u8,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Pos {
    Boundary,
    Pre,
    Start,
    Open,
    InCycle,
    Finish,
    Reset,
    HaltSample,
    EndBoundary,
}

pod_enum!(Pos: u8 {
    Boundary = 0, Pre = 1, Start = 2, Open = 3, InCycle = 4,
    Finish = 5, Reset = 6, HaltSample = 7, EndBoundary = 8,
});
pod_enum!(Space: u8 { Base = 0, Cb = 1, Ed = 2, Dd = 3, Fd = 4, Ddcb = 5, Fdcb = 6 });
pod_enum!(Segment: u8 { Normal = 0, Im0 = 1 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Decode {
    None,
    M1,
    Indexed,
    Im0,
}

pod_enum!(Decode: u8 { None = 0, M1 = 1, Indexed = 2, Im0 = 3 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum ResetFetch {
    None,
    HaltOpcode,
    Dummy,
}

pod_enum!(ResetFetch: u8 { None = 0, HaltOpcode = 1, Dummy = 2 });

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ResultLatch {
    pub effect: u64,
    pub data: u8,
    pub status: CycleStatus,
}

pod_struct!(ResultLatch { 1 => effect: u64, 2 => data: u8, 3 => status: CycleStatus });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent lines and continuation latches.
pub struct Z80State {
    pub regs: Registers,
    pub(crate) now: u64,
    pub(crate) seq: u32,
    pub(crate) pos: Pos,
    pub(crate) space: Space,
    pub(crate) decode: Decode,
    pub(crate) opcode: u8,
    pub(crate) entry: u16,
    pub(crate) segment: Segment,
    pub(crate) upc: u16,
    pub(crate) cond: u8,
    pub(crate) req: CycleReq,
    pub(crate) before_probed: bool,
    pub(crate) next_edge: u64,
    pub(crate) grant_at: u64,
    pub(crate) effect_at: Option<u64>,
    pub(crate) sample: Sampled<SampleInputs>,
    pub(crate) result: Option<ResultLatch>,
    pub(crate) word: u16,
    pub(crate) byte: u8,
    pub(crate) addr: u16,
    pub(crate) write: u8,
    pub(crate) nmi_accepted: u64,
    pub(crate) reset_seen: u64,
    pub(crate) halt: bool,
    pub(crate) busack: bool,
    pub(crate) boundary_owed: bool,
    pub(crate) m1_t2: Option<u64>,
    pub(crate) special_reset_pending: bool,
    pub(crate) reset_fetch: ResetFetch,
    pub(crate) instruction_active: bool,
    // One store on the fetch path. The out-of-range value denotes an
    // unknown start in a migrated mid-instruction state.
    pub(crate) instruction_pc: u32,
}

const UNKNOWN_PC: u32 = 1 << 16;

const ENTRIES_END: u16 = 1799;
const MICRO_OPS_END: u16 = 514;
const _: () = assert!(ENTRIES_END as usize == ENTRIES.len());
const _: () = assert!(MICRO_OPS_END as usize == MICRO_OPS.len());

// Keep the v3 File decoder tied to its original typed fields. Older files
// have no start PC for an instruction already in progress.
macro_rules! state_codec {
    ($($id:literal => $field:ident : $ty:ty $(; index($table:path))?),+ $(,)?) => {
        #[derive(Clone, Copy)]
        pub(crate) struct StateV3 { $($field: $ty),+ }
        pod_struct!(StateV3 { $($id => $field: $ty $(; index($table))?),+ });
        pod_struct!(Z80State { $($id => $field: $ty $(; index($table))?),+, 33 => instruction_pc: u32 => 0..65537 });
        impl From<Z80State> for StateV3 {
            fn from(s: Z80State) -> Self { Self { $($field: s.$field),+ } }
        }
        impl From<StateV3> for Z80State {
            fn from(s: StateV3) -> Self { Self { $($field: s.$field),+, instruction_pc: UNKNOWN_PC } }
        }
    };
}
state_codec! {
    1 => regs: Registers, 2 => now: u64, 3 => seq: u32, 4 => pos: Pos,
    5 => space: Space, 6 => decode: Decode, 7 => opcode: u8,
    8 => entry: u16; index(ENTRIES), 9 => segment: Segment,
    10 => upc: u16; index(MICRO_OPS), 11 => cond: u8, 12 => req: CycleReq,
    13 => before_probed: bool, 14 => next_edge: u64, 15 => sample: Sampled<SampleInputs>,
    16 => result: Option<ResultLatch>, 17 => word: u16, 18 => byte: u8,
    19 => addr: u16, 20 => write: u8, 21 => nmi_accepted: u64, 22 => reset_seen: u64,
    24 => halt: bool, 25 => busack: bool, 26 => boundary_owed: bool,
    27 => m1_t2: Option<u64>, 28 => special_reset_pending: bool, 29 => reset_fetch: ResetFetch,
    30 => instruction_active: bool, 31 => grant_at: u64, 32 => effect_at: Option<u64>,
}

pub struct Z80 {
    pub(crate) st: Z80State,
    pub(crate) cfg: Z80Config,
}

impl Z80 {
    /// Addresses already sampled by the active instruction, including
    /// prefixes, displacements and immediates. A pending first M1 read
    /// still sees a RAM edit. A sampled byte counts even before PC advances.
    pub fn debug_consumed_bytes(&self) -> impl Iterator<Item = u16> {
        self.debug_consumed_span()
            .into_iter()
            .flat_map(|(start, last)| {
                (0..=last.wrapping_sub(start)).map(move |i| start.wrapping_add(i))
            })
    }

    fn debug_consumed_span(&self) -> Option<(u16, u16)> {
        use crate::actions::{Action, Phase};

        let s = &self.st;
        if !s.instruction_active
            || (s.decode == Decode::M1 && s.space == Space::Base && s.result.is_none())
        {
            return None;
        }
        let start = u16::try_from(s.instruction_pc).ok()?;
        let uop = &MICRO_OPS[usize::from(s.upc)];
        // These final internal cycles redirect PC in prepare(), before
        // retirement. Recover the sequential PC without following a jump.
        let pc = s.regs.pc;
        let next = if s.pos == Pos::InCycle && s.decode == Decode::None {
            match Action::from(uop.act).1 {
                Phase::RelativeTarget => pc.wrapping_add_signed(-crate::operands::signed(s.byte)),
                Phase::Rewind => pc.wrapping_add(2),
                Phase::AluHigh
                | Phase::AluLow
                | Phase::Assert
                | Phase::BlockDestination
                | Phase::BlockSource
                | Phase::Compare
                | Phase::Data
                | Phase::DataHigh
                | Phase::DataLow
                | Phase::Displacement
                | Phase::DummyOpcode
                | Phase::ExchangeWriteFirst
                | Phase::ExchangeWriteSecond
                | Phase::IgnoreVector
                | Phase::Immediate
                | Phase::ImmediateHigh
                | Phase::ImmediateLow
                | Phase::IndexAddress
                | Phase::IndexedOpcode
                | Phase::Opcode
                | Phase::PortData
                | Phase::PortStore
                | Phase::PrefixByte
                | Phase::PushHigh
                | Phase::PushLow
                | Phase::RelativeOffset
                | Phase::RotateDigits
                | Phase::StackHigh
                | Phase::StackLow
                | Phase::Store
                | Phase::StoreHigh
                | Phase::StoreLow
                | Phase::VectorByte
                | Phase::VectorHigh
                | Phase::VectorLow
                | Phase::StackPointerLow
                | Phase::StackPointerHigh
                | Phase::SelectCall
                | Phase::SelectReturn
                | Phase::SelectRelative
                | Phase::SelectCompare
                | Phase::SelectTransfer
                | Phase::SelectInput
                | Phase::SelectOutput => pc,
            }
        } else {
            pc
        };
        // During an active instruction the PC-addressed cycles are its
        // opcode and operand reads. HALT refresh and IACK are outside it.
        let sampled = s.result.is_some()
            && (matches!(s.decode, Decode::M1 | Decode::Indexed)
                || (s.decode == Decode::None && uop.kind.uses_pc()));
        // Special reset can suppress the first opcode's PC increment.
        let last = if sampled || (next == start && s.special_reset_pending) {
            next
        } else {
            next.wrapping_sub(1)
        };
        Some((start, last))
    }

    #[must_use]
    pub fn debug_location(&self, retirement_owed: bool) -> Option<u16> {
        if self.st.instruction_active || retirement_owed {
            u16::try_from(self.st.instruction_pc).ok()
        } else {
            Some(self.st.regs.pc)
        }
    }

    /// Start at an instruction boundary with an explicit register image.
    #[must_use]
    pub const fn new(cfg: Z80Config, regs: Registers, edge: u64) -> Self {
        use top_bus::{CycleKind, SampleState, Size};
        use top_time::Time;

        const INACTIVE: Received = Received {
            level: 0,
            since: 0,
            edge_id: 0,
        };
        Self {
            cfg,
            st: Z80State {
                regs,
                now: edge,
                seq: 0,
                pos: Pos::Boundary,
                space: Space::Base,
                decode: Decode::None,
                opcode: 0,
                entry: 0,
                segment: Segment::Normal,
                upc: 0,
                cond: Cond::Next.raw(),
                req: CycleReq {
                    master: cfg.master,
                    seq: 0,
                    kind: CycleKind::Read,
                    addr: 0,
                    size: Size::Byte,
                    data: 0,
                    request: Time {
                        domain: cfg.domain,
                        edge,
                    },
                    fc: 0,
                    refresh: None,
                    extra_clocks: 0,
                },
                before_probed: false,
                next_edge: 0,
                grant_at: 0,
                effect_at: None,
                sample: Sampled {
                    state: SampleState::None,
                    edge: 0,
                    seen: SampleInputs {
                        busreq: INACTIVE,
                        int: INACTIVE,
                        nmi: INACTIVE,
                    },
                },
                result: None,
                word: 0,
                byte: 0,
                addr: 0,
                write: 0,
                nmi_accepted: 0,
                reset_seen: 0,
                halt: false,
                busack: false,
                boundary_owed: false,
                m1_t2: None,
                special_reset_pending: false,
                reset_fetch: ResetFetch::None,
                instruction_active: false,
                instruction_pc: UNKNOWN_PC,
            },
        }
    }

    /// Start with the deterministic register fill while RESET is held.
    #[must_use]
    pub const fn power_on(cfg: Z80Config, edge: u64) -> Self {
        let mut cpu = Self::new(cfg, Registers::power_on(), edge);
        cpu.st.pos = Pos::Reset;
        cpu
    }

    #[must_use]
    pub const fn state(&self) -> &Z80State {
        &self.st
    }

    /// Validate a debugger register-poke batch against the §4.2
    /// admissibility table without changing state. Direct pokes to the
    /// internal `wz`/`q`/`ei`/`p` latches are refused everywhere.
    ///
    /// # Errors
    /// `Refused` for an internal latch; `InvalidTarget` for `IM > 2`;
    /// `Unavailable` for a non-boundary cut, an active or owed
    /// instruction, `busack`, a pending special reset, or a PC poke at
    /// `HaltSample` / halted `Boundary`.
    pub fn debug_validate_registers(
        &self,
        regs: &[(DebugRegister, u64)],
    ) -> Result<(), DebugPokeError> {
        if regs.iter().any(|(r, _)| {
            matches!(
                r,
                DebugRegister::Wz | DebugRegister::Q | DebugRegister::Ei | DebugRegister::P
            )
        }) {
            return Err(DebugPokeError::Refused);
        }
        if regs.iter().any(|(r, v)| *r == DebugRegister::Im && *v > 2) {
            return Err(DebugPokeError::InvalidTarget);
        }
        let s = &self.st;
        if s.busack || s.special_reset_pending {
            return Err(DebugPokeError::Unavailable);
        }
        let has_pc = regs.iter().any(|(r, _)| *r == DebugRegister::Pc);
        match s.pos {
            Pos::Boundary if s.instruction_active || s.boundary_owed => {
                Err(DebugPokeError::Unavailable)
            }
            Pos::Boundary if s.halt => {
                if has_pc {
                    Err(DebugPokeError::Unavailable)
                } else {
                    Ok(())
                }
            }
            Pos::Boundary => Ok(()),
            Pos::HaltSample => {
                if has_pc {
                    Err(DebugPokeError::Unavailable)
                } else {
                    Ok(())
                }
            }
            _ => Err(DebugPokeError::Unavailable),
        }
    }

    /// Apply a validated debugger register-poke batch (§4.2). A PC poke
    /// writes `regs.pc` and `instruction_pc` and nothing else; an `IFF1`
    /// poke never sets the internal `ei` latch. Values are width-checked
    /// by the validating caller (`debug_validate_registers` plus the
    /// core range checks).
    #[allow(clippy::cast_possible_truncation)]
    pub fn debug_apply_registers(&mut self, regs: &[(DebugRegister, u64)]) {
        let st = &mut self.st;
        for (reg, value) in regs {
            let v = *value;
            match *reg {
                DebugRegister::A => st.regs.a = v as u8,
                DebugRegister::F => st.regs.f = v as u8,
                DebugRegister::Bc => st.regs.bc = v as u16,
                DebugRegister::De => st.regs.de = v as u16,
                DebugRegister::Hl => st.regs.hl = v as u16,
                DebugRegister::AfAlt => st.regs.af_alt = v as u16,
                DebugRegister::BcAlt => st.regs.bc_alt = v as u16,
                DebugRegister::DeAlt => st.regs.de_alt = v as u16,
                DebugRegister::HlAlt => st.regs.hl_alt = v as u16,
                DebugRegister::Ix => st.regs.ix = v as u16,
                DebugRegister::Iy => st.regs.iy = v as u16,
                DebugRegister::Sp => st.regs.sp = v as u16,
                DebugRegister::Pc => {
                    st.regs.pc = v as u16;
                    st.instruction_pc = v as u32;
                }
                DebugRegister::I => st.regs.i = v as u8,
                DebugRegister::R => st.regs.r = v as u8,
                DebugRegister::Im => st.regs.im = v as u8,
                DebugRegister::Iff1 => st.regs.iff1 = v != 0,
                DebugRegister::Iff2 => st.regs.iff2 = v != 0,
                DebugRegister::Wz | DebugRegister::Q | DebugRegister::Ei | DebugRegister::P => {}
            }
        }
    }

    #[must_use]
    pub const fn busack(&self) -> bool {
        self.st.busack
    }

    #[must_use]
    pub const fn held_in_reset(&self) -> bool {
        matches!(self.st.pos, Pos::Reset)
    }

    #[must_use]
    pub const fn halted(&self) -> bool {
        self.st.halt
    }

    /// Whether the CPU has acted on this edge of its reset input.
    #[must_use]
    pub const fn reset_taken(&self, edge_id: u64) -> bool {
        self.st.reset_seen == edge_id
    }
}

const INACTIVE_COND: u8 = Cond::Next.raw();

impl Z80State {
    /// Effect edge of a retired receipt whose CPU sample is still pending.
    /// Compositions use this to validate a future effect's bus witness.
    #[must_use]
    pub const fn retained_effect(&self) -> Option<u64> {
        match self.result {
            Some(result) => Some(result.effect),
            None => None,
        }
    }

    /// The CPU's own bus acknowledge, which the board drives onto its line.
    #[must_use]
    pub const fn busack(&self) -> bool {
        self.busack
    }

    /// Whether the CPU is held in reset, waiting for the release.
    #[must_use]
    pub const fn in_reset(&self) -> bool {
        matches!(self.pos, Pos::Reset)
    }

    /// Whether the CPU can stand here as a dormant master: sampling between
    /// HALT dummy cycles, held in reset, or holding the bus acknowledge.
    /// Only these positions move a dormant clock forward.
    #[must_use]
    pub const fn dormant_position(&self) -> bool {
        matches!(self.pos, Pos::HaltSample | Pos::Reset) || self.busack
    }

    /// Whether a dormant CPU stays stopped with these received bus request
    /// and INT levels until something wakes it. Held in reset it waits for
    /// the release. Sampling between HALT dummy cycles it stops only while
    /// no bus request and no interrupt it can take is present. Holding the
    /// bus, it stops only while the request stays asserted.
    #[must_use]
    pub const fn stays_dormant(&self, busreq: bool, int: bool) -> bool {
        match self.pos {
            Pos::Reset => true,
            Pos::HaltSample => {
                let interrupt = int && self.regs.iff1 && !self.regs.ei;
                !(busreq || interrupt || self.special_reset_pending)
            }
            _ => self.busack && busreq,
        }
    }

    /// The bus request, INT and NMI inputs the CPU last sampled, and the
    /// NMI edge count it has accepted.
    #[must_use]
    pub const fn sampled_inputs(&self) -> ([top_bus::Received; 3], u64) {
        let seen = self.sample.seen;
        ([seen.busreq, seen.int, seen.nmi], self.nmi_accepted)
    }

    pub(crate) fn has_selected_form(&self) -> bool {
        match self.pos {
            Pos::Boundary | Pos::EndBoundary | Pos::Reset | Pos::HaltSample => false,
            // A data-timed fetch selects its form only once the byte arrives.
            Pos::Pre | Pos::Start | Pos::Open | Pos::InCycle | Pos::Finish => {
                self.decode == Decode::None || self.result.is_some()
            }
        }
    }

    fn clear_inactive_form(&mut self) {
        self.restore_file_indices(0, 0);
        self.segment = Segment::Normal;
        self.cond = INACTIVE_COND;
    }
}

impl Stateful for Z80 {
    type Scalars = Z80State;
    type Config = Z80Config;
    const CHUNK: [u8; 4] = *b"Z80 ";
    const VERSION: u16 = 4;

    fn config(&self) -> &Self::Config {
        &self.cfg
    }
    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.st;
        if !out.has_selected_form() {
            out.clear_inactive_form();
        }
    }
    fn load_scalars(&mut self, src: &Self::Scalars) {
        self.st = *src;
    }

    fn validate(s: &Self::Scalars, cfg: &Self::Config) -> Result<(), StateError> {
        use top_bus::{SampleState, Size};
        // The decode kind selects a generated table row from `space`
        // (ADR-0004 §10: an index loaded from a state is range-checked).
        if s.upc >= MICRO_OPS_END
            || s.entry >= ENTRIES_END
            || (s.decode == Decode::Im0 && s.space != Space::Base)
            || (s.decode == Decode::Indexed && !matches!(s.space, Space::Ddcb | Space::Fdcb))
        {
            return Err(StateError::InvalidScalar);
        }
        let has_form = s.has_selected_form();
        if has_form {
            let span = ENTRIES
                .get(usize::from(s.entry))
                .and_then(|entry| entry.code(s.segment))
                .ok_or(StateError::InvalidScalar)?;
            if !(span.start..span.start + span.len).contains(&s.upc) {
                return Err(StateError::InvalidScalar);
            }
        } else if (s.entry, s.upc, s.segment as u8, s.cond) != (0, 0, 0, INACTIVE_COND) {
            return Err(StateError::InvalidScalar);
        }
        // A data-timed fetch selects its form from the byte that arrived,
        // and nothing moves the micro-op before that cycle commits. A
        // continuation further into the form has no edge for the outcome
        // the commit then prepares.
        if s.decode != Decode::None
            && let Some(result) = s.result
        {
            let entry = crate::DECODE[s.space as usize][usize::from(result.data)];
            let form = &ENTRIES[usize::from(entry)];
            let (segment, start) = if s.decode == Decode::Im0 {
                (Segment::Im0, form.im0_start)
            } else {
                (Segment::Normal, Some(form.start))
            };
            if (s.entry, s.segment, Some(s.upc), s.opcode) != (entry, segment, start, result.data) {
                return Err(StateError::InvalidScalar);
            }
        }
        let cond = Cond::from_raw(s.cond).ok_or(StateError::InvalidScalar)?;
        if has_form && matches!(s.pos, Pos::Start | Pos::Open | Pos::InCycle | Pos::Finish) {
            let act = crate::actions::Action::from(MICRO_OPS[usize::from(s.upc)].act);
            // Conditional return chooses its outcome during commit. A
            // data-timed fetch starts with Next even after its byte arrives.
            let valid = if s.decode != Decode::None || act.1.selects_at_commit() {
                cond.is_next()
            } else {
                crate::engine::edge_for(s.upc, cond).is_some()
            };
            if !valid {
                return Err(StateError::InvalidScalar);
            }
        }
        let sample_valid = match s.pos {
            Pos::Open => s.effect_at.is_none() && s.result.is_none(),
            Pos::InCycle => {
                s.sample.state == SampleState::Due
                    && s.sample.edge == s.now
                    && (s.result.is_none() || s.next_edge >= s.now)
            }
            Pos::Finish => {
                s.result.is_none()
                    && s.now == s.effect_at.unwrap_or(s.grant_at)
                    && (s.sample.state == SampleState::Taken || s.effect_at.is_some())
            }
            Pos::EndBoundary => s.sample.state == SampleState::Taken && s.sample.edge <= s.now,
            _ => s.sample.state == SampleState::None,
        };
        let bus_retry = matches!(s.pos, Pos::Start | Pos::Open)
            || (matches!(s.pos, Pos::InCycle | Pos::Finish)
                && (s.decode != Decode::None || !MICRO_OPS[usize::from(s.upc)].kind.is_internal()));
        if !sample_valid
            || (bus_retry && (s.req.seq != s.seq || s.req.request.edge > s.now))
            || s.req.size != Size::Byte
            || s.regs.im >= 3
            || s.req.master != cfg.master
            || s.req.request.domain != cfg.domain
            || (s.result.is_some() && s.pos != Pos::InCycle)
            || (s.pos == Pos::HaltSample && !s.halt)
            // An internal cycle is sampled one clock before its end.
            || (s.pos == Pos::InCycle
                && s.decode == Decode::None
                && crate::engine::bus_kind(MICRO_OPS[usize::from(s.upc)].kind).is_none()
                && s.next_edge != s.sample.edge.saturating_add(u64::from(cfg.period.get())))
            // The inputs are read when the sample is taken, and a sample
            // that is not due holds nothing.
            || (s.sample.state != SampleState::Taken
                && s.sample.seen != crate::state::SampleInputs::default())
            || (s.sample.state == SampleState::None && s.sample.edge != 0)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}
}
