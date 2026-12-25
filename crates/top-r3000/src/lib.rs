// SPDX-License-Identifier: MPL-2.0
//! MIPS I CPU core: LSI Logic `CW33300` (`LR33300` family), compatible with the
//! R3000A instruction set.
//!
//! # Used in
//!
//! - Sony `PlayStation`, every console model: inside the Sony `CXD8530BQ` /
//!   `CXD8530CQ` (early boards) and `CXD8606Q` / `AQ` / `BQ` / `CQ` (later
//!   boards) packages, together with the geometry coprocessor and the motion
//!   decoder \[1].
//!
//! # Overview
//!
//! A 32-bit little-endian RISC processor with thirty-two general registers,
//! the `HI` / `LO` pair, a five-stage pipeline and fixed 32-bit instructions.
//! It runs at 33,868,800 Hz (a 67,737,600 Hz oscillator halved) \[1]. There is
//! no floating-point unit and no translation buffer: addresses map through
//! fixed segments. The core has a 4 KiB instruction cache and no data cache.
//! Coprocessor 0 is the system control unit described below; coprocessor 2
//! is supplied by the board through [`Coprocessor`].
//!
//! Evidence labels: `official` is the MIPS family documentation \[2]\[3];
//! `doc` is the community hardware specification \[1], which rests on
//! hardware tests; anything weaker is named in the note and has an unknown.
//!
//! # Register / port map
//!
//! General registers (`official`): r0 reads zero and discards writes; r31
//! receives the return address of the linking jumps and branches. `HI` and
//! `LO` hold multiply and divide results.
//!
//! Coprocessor 0 (`doc` \[1]):
//!
//! | Index | Name | Access | Contents |
//! |---:|---|---|---|
//! | 3 | `BPC` | read / write | breakpoint on execute, address |
//! | 5 | `BDA` | read / write | breakpoint on data access, address |
//! | 6 | `TAR` | read | target of the branch whose delay slot raised an exception |
//! | 7 | `DCIC` | read / write | breakpoint control |
//! | 8 | `BadVaddr` | read | address of the last address error |
//! | 9 | `BDAM` | read / write | data breakpoint mask |
//! | 11 | `BPCM` | read / write | execute breakpoint mask |
//! | 12 | `SR` | read / write | status, see below |
//! | 13 | `CAUSE` | read; bits 9..8 write | exception cause, see below |
//! | 14 | `EPC` | read | return address of the last exception |
//! | 15 | `PRID` | read | `0x0000_0002` on the `CXD8606CQ` |
//! | 0–2, 4, 10 | none | | a move raises reserved instruction |
//! | 16–31 | none | | read undefined values (U-4500) |
//!
//! `SR` bits: 0 `IEc`, 1 `KUc`, 2 `IEp`, 3 `KUp`, 4 `IEo`, 5 `KUo` (the
//! three-deep interrupt-enable and mode stack; mode 1 is user), 15..8 `IM`
//! (interrupt mask), 16 `IsC` (isolate cache), 17 `SwC`, 18 `PZ`, 19 `CM`,
//! 20 `PE`, 21 `TS`, 22 `BEV` (vectors in ROM), 25 `RE`, 31..28 `CU3`..`CU0`
//! (coprocessor usable).
//!
//! `CAUSE` bits: 6..2 exception code, 9..8 software interrupt requests,
//! 15..10 hardware interrupt lines (only bit 10 is wired on this console),
//! 29..28 coprocessor number, 30 branch taken, 31 exception in a branch delay
//! slot. The number is bits 27..26 of the instruction for every exception, not
//! only for coprocessor unusable (`consensus` \[4]\[5]\[6]); a failed fetch
//! leaves zero (`single-source` \[4]).
//!
//! Cache control, a word at `0xFFFE_0130` inside the core (`doc` \[1]):
//! bit 2 `TAG` (tag test mode), bits 3 and 7 enable the scratchpad, bits 9..8
//! select the refill size (0 = two words, 1 = four), bit 11 enables the
//! instruction cache. The other bits are stored and have no
//! modelled effect.
//!
//! # Behaviour and quirks
//!
//! 1. **Decode** (`official` \[2]). The primary opcode is bits 31..26. Opcode
//!    0 selects by bits 5..0, opcode 1 by bits 20..16, opcodes 16–19 are the
//!    coprocessors. The table is in [`decode()`]. Encodings outside the MIPS I
//!    set raise reserved instruction. This core decodes the opcode-1 group
//!    partially: bit 16 alone selects "greater or equal", and the link form
//!    is taken when bits 20..17 equal `1000` (`doc` \[1], U-4502).
//! 2. **Branch delay** (`official`). The instruction after a jump or branch
//!    always executes. If it raises an exception, `EPC` is the address of the
//!    branch, `CAUSE` bit 31 is set, bit 30 tells whether the branch was
//!    taken, and after a taken branch `TAR` holds its destination (`doc`).
//!    Targets and return addresses count from the address fetched next. In
//!    the delay slot of a taken branch that is the first destination, not the
//!    following word (`consensus` \[4]\[5]\[6]).
//! 3. **Load delay** (`official`). A value loaded from memory or moved from a
//!    coprocessor reaches its register one instruction late: the next
//!    instruction still reads the old value. If that next instruction writes
//!    the same register itself, its value wins. If it is another load to the
//!    same register, the first load never becomes visible (`doc`).
//! 4. **Unaligned loads** (`official`). `LWL` and `LWR` merge with the
//!    register value, and when the previous instruction was a load to the
//!    same register they merge with that value in flight (`doc`). `SWL` and
//!    `SWR` write only the selected bytes of the aligned word.
//! 5. **Arithmetic traps** (`official`). `ADD`, `ADDI` and `SUB` raise
//!    overflow and leave the destination unchanged. The unsigned forms wrap.
//! 6. **Multiply and divide** (`doc`). A multiply takes 6, 9 or 13 cycles for
//!    a first operand below `0x800`, below `0x10_0000`, or larger (magnitude
//!    for the signed form); a divide takes 36. The unit runs in the
//!    background and `MFHI` / `MFLO` wait for it. Division by zero gives
//!    `LO = 0xFFFF_FFFF` (or 1 for a negative signed dividend) and
//!    `HI = dividend`; `0x8000_0000 / -1` gives `LO = 0x8000_0000`, `HI = 0`.
//! 7. **Interrupts** (`official`, quirk `doc`). An interrupt is taken before
//!    an instruction when `IEc` is set and `IM & CAUSE` is not zero. If that
//!    instruction is a coprocessor-2 command, the command still executes and
//!    `EPC` points at it, so it runs a second time on return unless the
//!    handler steps over it.
//! 8. **Exception entry** (`official`). The mode stack in `SR` shifts left by
//!    two (interrupts off, kernel mode), `CAUSE` receives the code, and
//!    control goes to `0x8000_0080`, or `0xBFC0_0180` when `BEV` is set.
//!    `RFE` shifts the stack right by two, leaving bits 5..4 alone. When an
//!    interrupt and a failed fetch coincide, the interrupt is taken (`doc`).
//! 9. **Address errors** (`official`). A fetch from an address that is not a
//!    multiple of four, a halfword or word access that is not aligned, or a
//!    user-mode access above `0x7FFF_FFFF` raises an address error and sets
//!    `BadVaddr`. A bus error leaves `BadVaddr` alone.
//! 10. **Instruction cache** (`doc`). 256 lines of four words, direct mapped
//!     by address bits 11..4, tag = physical bits 31..12 plus one valid bit
//!     per word. Fetches from `0xA000_0000`..`0xBFFF_FFFF` bypass it. On a
//!     miss the core reads from the missing word to the end of the line and
//!     marks those words valid; with a two-word refill size a miss on the
//!     first word reads two words only. Words of the same tag that were
//!     already valid stay valid (U-4503).
//! 11. **Cache isolation** (`doc`). While `IsC` is set, data accesses go to
//!     the instruction cache and never reach the bus. With `TAG` set a store
//!     writes the tag: the address part comes from the store address, the
//!     four valid bits from the low bits of the data. A load with `TAG` set
//!     returns the valid bits in 3..0 and in bit 4 whether the tag matches.
//!     Without `TAG`, loads and stores reach the cached words and leave the
//!     tag alone. The firmware uses both to flush the cache. Accesses
//!     narrower than a word are U-4504.
//! 12. **Coprocessors** (`doc`). Coprocessor 0 is usable in kernel mode or
//!     with `CU0`, except that registers 16 to 31 can be read in any mode.
//!     Its branch, load and store forms raise coprocessor unusable.
//!     Coprocessor 2 needs `CU2`; its branch condition is always false.
//!     Coprocessors 1 and 3 do not exist: their
//!     instructions raise coprocessor unusable (U-4502).
//! 13. **Not modelled yet.** The hardware breakpoints (`BPC`, `BDA`, `DCIC`
//!     and the masks) are stored and never match. Bus wait cycles belong to
//!     the board: [`Step::cycles`] counts the core's own cycles only. The
//!     document reports that `CU2` and coprocessor-2 register writes act two
//!     or three cycles late; here they act at once (U-4502).
//! 14. **Narrow stores** (`doc`). A byte or halfword store drives the whole
//!     register onto the bus. Memory takes the addressed bytes, but some
//!     32-bit device registers latch all of it. [`Bus::store`] therefore
//!     receives the unmasked register.
//!
//! # Known unknowns
//!
//! - U-4500: `PRID` of other core revisions, stored `SR` bits, registers 16–31.
//! - U-4502: partially decoded and coprocessor encodings.
//! - U-4503: extent and cost of an instruction-cache refill.
//! - U-4504: data accesses while the cache is isolated.
//!
//! # References
//!
//! 1. `psx-spx`, the `PlayStation` specification, pages "CPU Specifications",
//!    "Memory Map" (instruction cache) and "Memory Control" (cache control):
//!    <https://psx-spx.consoledev.net/cpuspecifications/>.
//! 2. IDT, *R30xx Family Software Reference Manual*, 1994: instruction
//!    encodings and semantics, exception model.
//! 3. LSI Logic, *CW33000 MIPS Embedded Processor User's Manual*, 1992: the
//!    nearest published manual of the core family.
//!
//! 4. ref: duckstation@c5a0ba997fe9c3f2e58bf057d2f027f81c1bac32:src/core/cpu_core.cpp:337-428,1866-1915,2335-2352
//! 5. ref: beetle-psx-libretro@afb665d0b73fe47baac70106baf85802ac0f57a2:mednafen/psx/cpu.c:1596-1636
//! 6. ares, through the single-step vectors generated from its interpreter,
//!    pinned in `corpus/singlestep/r3000.sha256`.
//!
//! This specification states hardware facts in original wording. References 4
//! and 5 were read for the two rules that cite them; no code was taken.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "register and instruction arithmetic uses explicit fixed-width bit patterns"
)]

/// First instruction address after reset \[2].
pub const RESET_VECTOR: u32 = 0xbfc0_0000;

/// Address of the cache control word inside the core \[1].
pub const CACHE_CONTROL: u32 = 0xfffe_0130;

/// Core clock in hertz \[1].
pub const CLOCK_HZ: u32 = 33_868_800;

/// Revision of the behaviour described above, stored in every snapshot.
pub const BEHAVIOUR_REV: u16 = 2;

pub mod cop0;
mod cpu;
mod decode;
mod disasm;
mod icache;
mod state;

pub use cpu::{Bus, BusFault, Coprocessor, Cpu, Exception, Step, Width};
pub use decode::{Class, Op, Word, decode};
pub use disasm::{Disassembly, REGISTER_NAMES, cop0_name};
pub use icache::{CACHE_LINES, CACHE_WORDS, ICache};
pub use state::{Load, Snapshot};
