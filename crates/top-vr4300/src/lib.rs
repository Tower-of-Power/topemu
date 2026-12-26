// SPDX-License-Identifier: MPL-2.0
//! NEC VR4300 (`µPD30200`, board marking `NUS-CPU`) 64-bit MIPS III CPU.
//!
//! # Used in
//!
//! - Nintendo 64, all board revisions. Later boards carry a shrink of the same
//!   design.
//!
//! # Overview
//!
//! Thirty-two 64-bit general registers (register 0 reads zero), `HI` and `LO`,
//! a 64-bit program counter, thirty-two 64-bit floating-point registers and a
//! system control coprocessor (CP0) with a 32-entry translation buffer. The
//! pipeline has five stages. On the Nintendo 64 the processor runs big-endian
//! at 93.75 MHz, 1.5 times the 62.5 MHz clock of the companion chip, and talks
//! to it over a 32-bit multiplexed bus, so a 64-bit access is two beats
//! \[1]\[2].
//!
//! [`Cpu::step`] executes one instruction or takes one exception (module
//! `step`). It joins the register model, CP0 with its write masks and timer,
//! the translation buffer, the integer instructions (module `alu`), jumps,
//! branches and traps (module `branch`), load and store addressing with the
//! unaligned merges (module `memory`), the floating-point unit (module
//! `fpu`), and the operating modes with their address segments (module
//! `segment`), and both caches (module `cache`). [`Instruction`] prints a word
//! as text. Module `interlock` has the waits between neighbouring
//! instructions and module `bus` the requests to memory.
//!
//! Evidence labels: `official` means NEC's manual \[1], read for this crate.
//! `hardware-verified` means the expected results of the test suite \[3],
//! which its authors checked on consoles; it outranks the manual where they
//! differ.
//!
//! # Register / port map
//!
//! ```text
//! CP0  Name       Width  Written by software          Notes
//!  0   Index      32     P (31), index (5..0)
//!  1   Random     32     read only                    Wired..31, counts down
//!  2   EntryLo0   64     PFN (25..6), C, D, V, G      bits 29..26 also stick
//!  3   EntryLo1   64     as EntryLo0
//!  4   Context    64     PTEBase (63..23)             BadVPN2 set on a miss
//!  5   PageMask   32     mask (24..13)
//!  6   Wired      32     (5..0)                       a write sets Random to 31, one instruction late
//!  8   BadVAddr   64     read only
//!  9   Count      32     all                          +1 every second clock
//! 10   EntryHi    64     R (63..62), VPN2, ASID (7..0)
//! 11   Compare    32     all                          a write clears IP7
//! 12   Status     32     see `cp0::status`
//! 13   Cause      32     IP1..IP0 only                see `cp0::cause`
//! 14   EPC        64     all
//! 15   PRId       32     read only                    implementation 0x0B
//! 16   Config     32     EP, BE, CU, K0
//! 17   LLAddr     32     all
//! 18   WatchLo    32     address, R, W
//! 19   WatchHi    32     (3..0)
//! 20   XContext   64     PTEBase (63..33)
//! 26   PErr       32     (7..0)                       no parity on this part
//! 27   CacheErr   32     read only, zero
//! 28   TagLo      32     PTagLo (27..8), PState (7..6)
//! 29   TagHi      32     zero
//! 30   ErrorEPC   64     all
//! ```
//!
//! All rows are `official` \[1] ch. 5 and 6. Registers 7, 21 to 25 and 31 hold
//! nothing and read back the last value written to any CP0 register
//! (`hardware-verified` \[3]).
//!
//! # Behaviour and quirks
//!
//! 1. Results of 32-bit operations are sign-extended to 64 bits. A 32-bit
//!    operation on an operand that is not a sign-extended 32-bit value has
//!    a meaningless result according to the manual (`official` \[1] p. 68).
//! 2. A branch executes the following instruction (the delay slot) before the
//!    target. The "likely" branches cancel the delay slot when the branch is
//!    not taken (`official` \[1] pp. 78 to 80).
//! 3. An exception taken in a delay slot records the address of the branch in
//!    `EPC` and sets `Cause.BD`. While `Status.EXL` is set, a further
//!    exception leaves `EPC` and `Cause.BD` alone and uses the general vector
//!    (`official` \[1] ch. 6). See [`Cp0::enter`].
//! 4. `Count` advances once every two pipeline clocks. When it equals
//!    `Compare`, interrupt 7 is raised and stays raised until `Compare` is
//!    written (`official` \[1] ch. 6). See [`Cp0::advance`].
//! 5. Multiply and divide take several pipeline clocks: 5 for 32-bit multiply,
//!    8 for 64-bit multiply, 37 for 32-bit divide, 69 for 64-bit divide
//!    (`official` \[1] table 3-12). See [`clocks`].
//! 6. The floating-point unit shares the integer data path. Its operations
//!    stall the pipeline for their whole duration, and operand classes the
//!    hardware does not handle raise the unimplemented operation exception
//!    (`official` \[1] table 7-14 and `hardware-verified` \[3]). See [`fpu`].
//! 7. An instruction that uses the result of the load just before it waits one
//!    clock (`official` \[1] section 4.6). See module `interlock`.
//! 8. Vectors: reset and non-maskable interrupt at `0xBFC0_0000`; with
//!    `Status.BEV` clear the base is `0x8000_0000`, with it set
//!    `0xBFC0_0200`; offsets `0x000` (32-bit refill), `0x080` (64-bit refill)
//!    and `0x180` (everything else). All are sign-extended to 64 bits
//!    (`official` \[1] ch. 6).
//!
//! # Known unknowns
//!
//! - U-5101: latency of each CP0 write as software observes it, except
//!   `Wired` on `Random`.
//! - U-5102: whether an instruction that stalls the pipeline steps `Random`
//!   once or once per clock.
//! - U-5103: how long memory takes to answer.
//! - U-5104: coprocessor 2 load and store forms, and the `CACHE` codes
//!   without a documented operation.
//! - U-5105: 32-bit operations other than `SRA` on operands that are not
//!   sign-extended.
//! - U-5106: `LWR` with 32-bit addressing.
//! - U-5107: `CFC1` of a control register that does not exist.
//!
//! # References
//!
//! 1. NEC, *VR4300, VR4305, VR4310 User's Manual*, document
//!    U10504EJ7V0UM00, page numbers of that edition.
//! 2. N64brew wiki, *Motherboard*, <https://n64brew.dev/wiki/Motherboard>,
//!    section "CPU" (clock value read 2026-12-23).
//! 3. n64-systemtest (MIT), <https://github.com/lemmy-64/n64-systemtest>,
//!    commit `196f5421173220eb2f63a7a99c64795dc0ea0698`, `src/tests/cop0`,
//!    `src/tests/tlb`, `src/tests/arithmetic`, `src/tests/cop_unusable`,
//!    `src/tests/cop1`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "register and instruction arithmetic uses explicit fixed-width bit patterns"
)]

extern crate alloc;

pub mod alu;
mod blocks;
pub mod branch;
pub mod bus;
pub mod cache;
pub mod cp0;
mod decode;
mod disassemble;
mod exception;
pub mod fpu;
pub mod interlock;
pub mod memory;
pub mod segment;
mod state;
mod step;
mod tlb;

pub use blocks::DecodedBlocks;
pub use bus::{Access, Bus};
pub use cache::{DataCache, InstructionCache};
pub use cp0::{Cp0, Register};
pub use decode::{
    Format, Op, clocks, decode, float_clocks, format, funct, immediate, opcode, rd, rs, rt, sa,
    signed_immediate, target, word_clocks,
};
pub use disassemble::Instruction;
pub use exception::{Exception, Vector};
pub use interlock::{EXCEPTION_CLOCKS, Interlock};
pub use state::{Delay, Registers};
pub use step::{CPU_CHUNK, CPU_VERSION, Cpu, IDLE_CLOCKS, Part, Pending, Step};
pub use tlb::{TLB_ENTRIES, Tlb, TlbEntry, TlbFault, Translation};

/// Address of the first instruction after a cold reset, a soft reset or a
/// non-maskable interrupt, sign-extended (`official` \[1] ch. 6).
pub const RESET_VECTOR: u64 = 0xffff_ffff_bfc0_0000;

/// Pipeline clock on the Nintendo 64 in hertz: 62.5 MHz times 3/2 \[2].
pub const N64_CLOCK_HZ: u32 = 93_750_000;
