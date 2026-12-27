// SPDX-License-Identifier: MPL-2.0
//! # MC68000 state: registers, reset and byte lanes
//!
//! Spec sections 1.2 and 2 (see the crate header in `lib.rs`). The
//! `Scalars` state in this module carries the micro-architectural latches
//! listed here; the engine in `engine.rs` consumes them.
//! ### 1.2 Power-On and External Reset State
//!
//! When both external `/RESET` and `/HALT` are asserted (held low for ≥100 ms on cold power-up or ≥10 CPU clocks on warm reset; ≥132 clocks if a `RESET` instruction could be in flight), upon deassertion the MC68000 executes the Group 0 Reset sequence (`MC68000UM §5.5, §6.3.1`; `ref: fx68k@0602ee4:fx68k.sv:539-545,1970-1972`; `ref: mame@460cd42:src/devices/cpu/m68000/m68000-sip.cpp` `state_reset_ip`):
//!
//! 1. Warm reset writes `SR ← (old_SR & $001F) | $2700`. That clears `T`, sets `S`, sets `I2–I0 = 7`, and **keeps the previous CCR** (`X, N, Z, V, C`). It is not a literal store of `$2700` when the CCR was nonzero (`consensus`: `ref: mame@3a471a0:src/devices/cpu/m68000/m68000-sip.cpp` reset state; `MC68000UM §6.3.1`). Cold power-on is a different case: FX68K clears the CCR (`ref: fx68k@0602ee4:fx68kAlu.sv:443-444`) and the UM calls the power-on CCR unaffected or undefined. This spec does not pick one cold value.
//! 2. `D0–D7`, `A0–A6`, and `USP` are **not modified** by reset (undefined at cold power-up; preserved across warm reset).
//! 3. `STOPPED` and `HALTED` states are cleared; `Tpend` and `intPend` latches are cleared; `prevNmi` is cleared. The E-clock divider is free-running. FX68K clears that divider on power-up (`ref: fx68k@0602ee4:fx68k.sv:468-504`). The E-clock phase at the clock on which `/RESET` and `/HALT` are released is **unknown** (related: `U-0059`).
//! 4. Reset bus sequence. UM Table 8-14 times RESET as **`40(6/0)`**, from the sample on which `/RESET` and `/HALT` are both negated until the first instruction starts (`official`, `MC68000UM` Table 8-14 note). The six supervisor-program reads below are 24 clocks. The other **16 clocks are idle**, and they are not one interval:
//!    - **8 clocks** are the microcode setup (`rstp3`–`rstp6`), carried forward from the original draft's microcode reading.
//!    - The other **8 clocks** are whatever startup and synchronizer idle is required to make 24 + 16 = 40. This revision did not re-time that split on a core. It is not "4–8 clocks".
//!    - Read supervisor-program word at `$000000` → `SSP[31:16]` (4 clocks, `FC = 110`).
//!    - Read supervisor-program word at `$000002` → `SSP[15:0]` (4 clocks, `FC = 110`).
//!    - Read supervisor-program word at `$000004` → `PC[31:16]` (4 clocks, `FC = 110`).
//!    - Read supervisor-program word at `$000006` → `PC[15:0]` (4 clocks, `FC = 110`).
//!    - These six reads are supervisor **program**. They are not the §6 `nV` / `nv` tokens, which are supervisor **data** vector fetches.
//!    - If the loaded `PC` is odd, an Address Error occurs during the first instruction prefetch (which, being a Group 0 exception inside Reset processing, causes an immediate **Double Bus Fault** → `HALTED`).
//!    - Prefetch word at `PC` → `IRC`, transfer `IRC → IR` (`np`, 4 clocks, `FC = 110`).
//!    - Prefetch word at `PC + 2` → `IRC`, transfer `IR → IRD` (`np`, 4 clocks, `FC = 110`), advance internal `PC` to `PC + 2` (next prefetch address `AU = PC + 4`), begin executing `IRD`.
//!
//! Note: On Mega Drive with TMSS enabled (VA6+), the initial vectors at `$000000–$000007` are served from the TMSS boot ROM rather than the cartridge. Vector reads during Reset use **Supervisor Program** space (`FC = 110`), whereas all other exception vector fetches use **Supervisor Data** space (`FC = 101`) (`ref: mame@460cd42:src/devices/cpu/m68000/m68000-sip.cpp` `state_reset_ip` vs `trap6`; `MC68000UM Table 6-1`).
//!
//! ---
//!
//! ## 2. Programmer's Model & Internal Micro-Architectural State
//!
//! ### 2.1 Architectural Registers
//!
//! | Register | Width | Description |
//! |---|---|---|
//! | `D0–D7` | 32-bit | General-purpose data registers. Byte (`.B`) operations read/write bits `7:0` and preserve bits `31:8`. Word (`.W`) operations read/write bits `15:0` and preserve bits `31:16`. Long (`.L`) operations read/write all 32 bits. |
//! | `A0–A6` | 32-bit | Address registers. Full 32 bits are maintained internally and pushed or pulled on the stack. Byte operations on `An` are illegal. A word-sized **source** is not the same thing as a word-sized **write**. `ADDA.W` / `SUBA.W` sign-extend the source, then add or subtract the full 32-bit `An` (CCR unchanged). `MOVEA.W` and `MOVEM.W` sign-extend the loaded word into the whole `An`. `ADDQ.W` / `SUBQ.W` to `An` add or subtract a positive quick immediate (`1..8`; an encoded `0` means `8`) to the full 32-bit register; `.W` and `.L` are the same 32-bit operation and the CCR is unchanged. `MULU` / `MULS` / `DIVU` / `DIVS` write all 32 bits of `Dn` even though the source operand is 16 bits. |
//! | `A7` (`USP` / `SSP`) | 32-bit | Active stack pointer. When `SR.S = 0`, `A7` aliases `USP` (User Stack Pointer). When `SR.S = 1`, `A7` aliases `SSP` (Supervisor Stack Pointer). Switching `SR.S` swaps the active `A7` bank immediately. |
//! | `PC` | 32-bit internal, 24-bit external | Program Counter. All PC-relative, branch, and stack-push arithmetic is 32-bit (e.g., upper byte bits `31:24` are preserved across `BSR`/`JSR`/exception stacking and `RTS`/`RTE`). When placed on the external address bus, only bits `23:1` (plus `A0` decoded into `/UDS`/`/LDS`) are driven; bits `31:24` are truncated on bus access. |
//! | `SR` | 16-bit | Status Register (system byte `15:8`, user CCR `7:0`). Unimplemented bits (`14, 12, 11, 7, 6, 5`) always read as `0` and ignore writes (mask `$A71F`). |
//!
//! #### Status Register (`SR`) Bit Layout
//!
//! | Bit | Name | Access | Meaning |
//! |---|---|---|---|
//! | 15 | `T` | Supervisor | Trace enable. When `1` at the start of an instruction, a Trace exception (vector 9) is taken immediately upon completion of that instruction (unless superseded by a Group 0 or higher-priority exception; see §6.1). |
//! | 14 | `0` | — | Unimplemented on MC68000 (reads `0`, writes ignored). |
//! | 13 | `S` | Supervisor | Supervisor mode (`1` = Supervisor, `0` = User). |
//! | 12–11 | `00` | — | Unimplemented on MC68000 (reads `0`, writes ignored). |
//! | 10–8 | `I2–I0` | Supervisor | Interrupt Priority Mask (`0–7`). A stable level `1–6` is accepted when it is greater than `I`. Level `7` is accepted on a rising edge even when `I` is already `7`, and a level `7` that is still present is accepted again by the level comparison once `I` drops below `7` (§6.3). The Mega Drive main CPU cannot produce level 7. |
//! | 7–5 | `000` | — | Unimplemented (reads `0`, writes ignored). |
//! | 4 | `X` | User (CCR) | Extend flag (multi-precision arithmetic carry/borrow and shift-out). |
//! | 3 | `N` | User (CCR) | Negative flag (MSB of result). |
//! | 2 | `Z` | User (CCR) | Zero flag (`1` when result is zero; `ADDX`/`SUBX`/`NEGX`/`ABCD`/`SBCD`/`NBCD` only clear `Z` if nonzero and never set `Z`). |
//! | 1 | `V` | User (CCR) | Two's-complement signed overflow flag. |
//! | 0 | `C` | User (CCR) | Carry / borrow flag. |
//!
//! ### 2.2 Required Micro-Architectural State (for Cycle/Prefetch Accuracy)
//!
//! To build a bus-cycle-exact micro-op core, the CPU state must also track:
//!
//! - **`IRC` (16-bit)**: Instruction prefetch input buffer (holds the most recently fetched program word).
//! - **`IR` (16-bit)**: Current instruction register awaiting decode (loaded from `IRC`).
//! - **`IRD` (16-bit)**: Currently executing decoded instruction register (loaded from `IR`; pushed into Group 0 exception stack frames and supplies bits `15:5` of the Group 0 SSW).
//! - **`PC` / `AU` (32-bit)**: Internal program counter tracking the next word to prefetch. In steady state at instruction start for an opcode located at address `P`: `IRD = mem[P]`, `IRC = mem[P + 2]`, and the next prefetch address is `P + 4` (this is why MAME's `m_au` and `SingleStepTests/m68000`'s `pc` field sit at `P + 4`).
//! - **`e_counter` (0..9)**: Free-running modulo-10 CPU-clock counter driving the `E` clock (`0..5` low, `6..9` high).
//! - **`ipl_raw`, `ipl_latched` (0..7), `prev_nmi`, `int_pend`, `inl` (0..7)**: 2-clock `/IPL` synchronizer/debouncer, pending interrupt latch, and latched interrupt level (`inl`).
//! - **`trace_pend` (`Tpend`)**: Latched from `SR.T` at the start of each instruction.
//! - **`stopped`, `halted`**: `STOP` wait state and Double Bus Fault `HALT` state.
//! - **`in_group0_exception`**: Flag tracking active Reset / Address Error / Bus Error processing; any Address Error or Bus Error while `true` triggers an immediate Double Bus Fault (`halted = true`).
//!
//! ### 2.3 Endianness, Byte Lanes, and Alignment
//!
//! - **Big-endian**: Multi-byte values store the most significant byte at the lowest address (`addr` = MSB, `addr + 1` = LSB for words; `addr` = bits `31:24`, `addr + 3` = bits `7:0` for longs).
//! - **16-bit bus byte lanes** (`MC68000UM Table 3-1`; `ref: fx68k@0602ee4:fx68k.sv:1761-1788`):
//!   - **Word access** (must have `A0 = 0`): `/UDS = 0`, `/LDS = 0`; `D15–D8` = even byte (`addr`), `D7–D0` = odd byte (`addr + 1`).
//!   - **Even byte access** (`A0 = 0`): `/UDS = 0`, `/LDS = 1`; data transferred on `D15–D8`.
//!   - **Odd byte access** (`A0 = 1`): `/UDS = 1`, `/LDS = 0`; data transferred on `D7–D0`.
//!   - **Byte write replication**: On a byte write, the MC68000 drives the same 8-bit value onto **both** `D15–D8` and `D7–D0` (`(val << 8) | val`), while asserting only `/UDS` (even) or `/LDS` (odd). (Mega Drive hardware with 16-bit word-only decode, such as VDP data/control ports `$C00000–$C00007`, observes this duplicated 16-bit word on byte writes!)
//! - **Alignment**: Any word or longword data access or instruction fetch with `A0 = 1` triggers an **Address Error** (vector 3) before committing the bus transfer. Byte accesses to any even or odd address are always aligned and never cause an Address Error. Longword accesses consist of two separate 16-bit word bus cycles; if the base address is odd, Address Error fires on the first word cycle.
#![allow(clippy::cast_possible_truncation)]

use top_bus::{AsyncIn, CycleStatus, Received, Sampled};
use top_state::{pod_enum, pod_struct};
use top_time::ClockDef;

use crate::{Cond, ENTRIES, MICRO_OPS};

pub const SR_MASK: u16 = 0xa71f;
pub const SUPERVISOR: u16 = 0x2000;
pub const TRACE: u16 = 0x8000;

/// Identity for one instance. The bus composition applies the board's
/// TAS write-back policy when it receives an RMW write.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub master: u8,
    pub clock: ClockDef,
}

/// Board-filtered IPL level and combined external reset/halt request.
/// A level of one on reset means asserted.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Inputs {
    pub ipl: Received,
    pub reset: AsyncIn,
}

pod_struct!(Inputs { 1 => ipl: Received, 2 => reset: AsyncIn });

/// A prefilled instruction boundary, with AU pointing two words ahead.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Registers {
    pub d: [u32; 8],
    pub a: [u32; 7],
    pub usp: u32,
    pub ssp: u32,
    pub sr: u16,
    pub au: u32,
    pub ird: u16,
    pub irc: u16,
}

impl Registers {
    #[must_use]
    pub fn sample(&self, pc: Option<u32>) -> top_bus::observe::RegisterSample {
        let mut address = [0; 8];
        address[..7].copy_from_slice(&self.a);
        address[7] = if self.sr & 0x2000 != 0 {
            self.ssp
        } else {
            self.usp
        };
        top_bus::observe::RegisterSample::M68k {
            data: self.d,
            address,
            pc,
            sr: self.sr,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Position {
    Boundary = 0,
    Pre = 1,
    Start = 2,
    InCycle = 3,
    Finish = 4,
}
pod_enum!(Position: u8 { Boundary = 0, Pre = 1, Start = 2, InCycle = 3, Finish = 4 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum RunState {
    Running = 0,
    Stopped = 1,
    Halted = 2,
    InReset = 3,
}
pod_enum!(RunState: u8 { Running = 0, Stopped = 1, Halted = 2, InReset = 3 });

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum Store {
    None,
    Operand,
    OperandHigh,
    OperandLow,
    TargetHigh,
    TargetLow,
    MovepByte,
    MovemWord,
    MovemLow,
    SspLow,
    MovemHigh,
}

impl Store {
    pub(crate) const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Store::None),
            1 => Some(Store::Operand),
            2 => Some(Store::OperandHigh),
            3 => Some(Store::OperandLow),
            4 => Some(Store::TargetHigh),
            5 => Some(Store::TargetLow),
            6 => Some(Store::MovepByte),
            7 => Some(Store::MovemWord),
            8 => Some(Store::MovemLow),
            10 => Some(Store::SspLow),
            11 => Some(Store::MovemHigh),
            _ => None,
        }
    }

    pub(crate) const fn raw(self) -> u8 {
        match self {
            Store::None => 0,
            Store::Operand => 1,
            Store::OperandHigh => 2,
            Store::OperandLow => 3,
            Store::TargetHigh => 4,
            Store::TargetLow => 5,
            Store::MovepByte => 6,
            Store::MovemWord => 7,
            Store::MovemLow => 8,
            Store::SspLow => 10,
            Store::MovemHigh => 11,
        }
    }

    pub(crate) const fn completes_movem_register(self) -> bool {
        match self {
            Store::MovemWord | Store::MovemLow => true,
            Store::None
            | Store::Operand
            | Store::OperandHigh
            | Store::OperandLow
            | Store::TargetHigh
            | Store::TargetLow
            | Store::MovepByte
            | Store::SspLow
            | Store::MovemHigh => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Writeback {
    pub reg: u8,
    pub value: u32,
}
pod_struct!(Writeback { 1 => reg: u8 => 0..16, 2 => value: u32 });

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Completed {
    pub end: u64,
    pub effect: u64,
    pub data: u32,
    pub status: CycleStatus,
}
pod_struct!(Completed { 1 => end: u64, 2 => effect: u64, 3 => data: u32, 4 => status: CycleStatus });

/// All mutable state required to resume at a bus or sample stop point.
#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Scalars {
    pub(crate) d: [u32; 8],
    pub(crate) a: [u32; 8],
    pub(crate) inactive_sp: u32,
    pub(crate) sr: u16,
    pub(crate) au: u32,
    pub(crate) irc: u16,
    pub(crate) ir: u16,
    pub(crate) ird: u16,
    pub(crate) now: u64,
    pub(crate) entry: u16,
    pub(crate) seg: u8,
    pub(crate) upc: u16,
    pub(crate) pos: Position,
    pub(crate) cond: u8,
    pub(crate) seq: u32,
    pub(crate) run_state: RunState,
    pub(crate) group0: bool,
    pub(crate) exception: bool,
    pub(crate) trace: bool,
    pub(crate) pending: u8,
    pub(crate) inl: u8,
    pub(crate) accepted: u64,
    pub(crate) acknowledged: u64,
    pub(crate) mask_raised: u64,
    pub(crate) pre: Sampled<Received>,
    pub(crate) inside: Sampled<Received>,
    pub(crate) sample_edge_known: bool,
    pub(crate) grant_at: u64,
    pub(crate) finish_at: Option<u64>,
    pub(crate) completed: Option<Completed>,
    pub(crate) announced: bool,
    pub(crate) reset_pulse: bool,
    pub(crate) reset_seen: u64,
    pub(crate) retiring: bool,
    pub(crate) stop_pending: bool,
    pub(crate) polled_ipl: Received,
    pub(crate) instr_pc: u32,
    pub(crate) addr: u32,
    pub(crate) out: u32,
    pub(crate) data: u32,
    pub(crate) ea: u32,
    pub(crate) operand: u32,
    pub(crate) temp: u32,
    pub(crate) target: u32,
    pub(crate) count: u8,
    pub(crate) mask: u16,
    pub(crate) store: u8,
    pub(crate) commit_reg: Option<Writeback>,
    pub(crate) commit_flags: Option<u16>,
    pub(crate) result_reg: Option<Writeback>,
    pub(crate) result_flags: Option<u16>,
    pub(crate) vector: u8,
    pub(crate) frame_pc: u32,
    pub(crate) frame_sr: u16,
    pub(crate) fault_addr: u32,
    pub(crate) fault_ir: u16,
    pub(crate) fault_ssw: u16,
    pub(crate) accesses: u8,
}

pod_struct!(Scalars {
    1 => d: [u32; 8], 2 => a: [u32; 8], 3 => inactive_sp: u32,
    4 => sr: u16, 5 => au: u32, 6 => irc: u16, 7 => ir: u16, 8 => ird: u16,
    9 => now: u64, 11 => entry: u16; index(ENTRIES),
    12 => seg: u8 => 0..3, 13 => upc: u16; index(MICRO_OPS),
    14 => pos: Position, 15 => cond: u8, 16 => seq: u32,
    17 => run_state: RunState, 18 => group0: bool, 19 => exception: bool, 20 => trace: bool,
    21 => pending: u8 => 0..8, 22 => inl: u8 => 0..8, 23 => accepted: u64,
    24 => acknowledged: u64, 25 => mask_raised: u64, 26 => pre: Sampled<Received>,
    27 => inside: Sampled<Received>, 28 => sample_edge_known: bool, 29 => finish_at: Option<u64>,
    30 => completed: Option<Completed>, 31 => announced: bool, 32 => reset_pulse: bool,
    33 => reset_seen: u64, 34 => retiring: bool, 35 => instr_pc: u32,
    36 => addr: u32, 37 => out: u32, 38 => data: u32, 39 => ea: u32, 40 => operand: u32,
    41 => temp: u32, 42 => target: u32, 43 => count: u8 => 0..77, 44 => mask: u16,
    45 => store: u8 => 0..(Store::MovemHigh.raw() + 1), 46 => commit_reg: Option<Writeback>, 47 => commit_flags: Option<u16>,
    48 => result_reg: Option<Writeback>, 49 => result_flags: Option<u16>, 50 => vector: u8,
    51 => frame_pc: u32, 52 => frame_sr: u16, 53 => fault_addr: u32, 54 => fault_ir: u16,
    55 => fault_ssw: u16, 56 => stop_pending: bool, 57 => polled_ipl: Received, 58 => grant_at: u64,
    59 => accesses: u8,
});

pub(crate) const INACTIVE_COND: u8 = Cond::Next.raw();

impl Scalars {
    /// Last external reset capture settled by this processor, including a
    /// capture dismissed at the end of its own RESET pulse.
    #[must_use]
    pub const fn reset_seen(&self) -> u64 {
        self.reset_seen
    }

    /// Whether the RESET instruction is driving the pin and deferring
    /// external reset captures.
    #[must_use]
    pub const fn reset_output(&self) -> bool {
        self.reset_pulse
    }

    /// Key and timing accepted by the current post-start bus continuation.
    #[must_use]
    pub const fn active_grant(&self) -> Option<(u32, u64, Option<u64>)> {
        if matches!(self.pos, Position::InCycle | Position::Finish) {
            Some((self.seq, self.grant_at, self.finish_at))
        } else {
            None
        }
    }

    pub(crate) fn has_selected_form(&self) -> bool {
        self.pos != Position::Boundary
    }

    pub(crate) fn clear_inactive_form(&mut self) {
        self.restore_file_indices(0, 0);
        self.seg = 0;
        self.cond = INACTIVE_COND;
    }

    pub(crate) fn new(regs: Registers, now: u64) -> Self {
        let sr = regs.sr & SR_MASK;
        let (sp, inactive_sp) = if sr & SUPERVISOR != 0 {
            (regs.ssp, regs.usp)
        } else {
            (regs.usp, regs.ssp)
        };
        let [a0, a1, a2, a3, a4, a5, a6] = regs.a;
        Self {
            d: regs.d,
            a: [a0, a1, a2, a3, a4, a5, a6, sp],
            inactive_sp,
            sr,
            au: regs.au,
            irc: regs.irc,
            ir: regs.ird,
            ird: regs.ird,
            now,
            entry: 0,
            seg: 0,
            upc: 0,
            pos: Position::Boundary,
            cond: Cond::Next.raw(),
            seq: 0,
            run_state: RunState::Running,
            group0: false,
            exception: false,
            trace: false,
            pending: 0,
            inl: 0,
            accepted: 0,
            acknowledged: 0,
            mask_raised: 0,
            pre: Sampled::default(),
            inside: Sampled::default(),
            sample_edge_known: false,
            grant_at: 0,
            finish_at: None,
            completed: None,
            announced: false,
            reset_pulse: false,
            reset_seen: 0,
            retiring: false,
            stop_pending: false,
            polled_ipl: Received::default(),
            instr_pc: regs.au.wrapping_sub(4),
            addr: 0,
            out: 0,
            data: 0,
            ea: 0,
            operand: 0,
            temp: 0,
            target: 0,
            count: 0,
            mask: 0,
            store: Store::None.raw(),
            commit_reg: None,
            commit_flags: None,
            result_reg: None,
            result_flags: None,
            vector: 0,
            frame_pc: 0,
            frame_sr: 0,
            fault_addr: 0,
            fault_ir: 0,
            fault_ssw: 0,
            accesses: 0,
        }
    }

    pub(crate) fn set_sr(&mut self, sr: u16) {
        if (self.sr ^ sr) & SUPERVISOR != 0 {
            core::mem::swap(&mut self.a[7], &mut self.inactive_sp);
        }
        if self.sr & 0x700 != 0x700 && sr & 0x700 == 0x700 {
            self.mask_raised = self.now;
        }
        self.sr = sr & SR_MASK;
    }

    pub(crate) fn reg(&self, reg: u8) -> u32 {
        if reg & 8 == 0 {
            self.d[usize::from(reg & 7)]
        } else {
            self.a[usize::from(reg & 7)]
        }
    }

    pub(crate) fn write_reg(&mut self, reg: u8, value: u32) {
        if reg & 8 == 0 {
            self.d[usize::from(reg & 7)] = value;
        } else {
            self.a[usize::from(reg & 7)] = value;
        }
    }
}
