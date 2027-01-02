// SPDX-License-Identifier: MPL-2.0
//! ARM60 (`ARMv3`, big-endian) — VLSI `VY86C060` / Panasonic `DA86C06020XV`, GEC Plessey /
//! Zarlink `P60ARM` / `P60ARM-B` / `P60ARMCP` — instruction set delta against [`crate::armv4t`],
//! cycle timing, board pin strapping, exceptions, and the big-endian `top-bus` lane contract.
//!
//! # Used in
//!
//! - **3DO Interactive Multiplayer** (M-3DO, epic #422, issue #436):
//!   - Panasonic REAL FZ-1 (`DA86C06020XV`, discrete MADAM `MN7A020UDA` + CLIO, NTSC and PAL)
//!     \[5]\[6].
//!   - Panasonic REAL FZ-10 (`DA86C06020XV`, integrated ANVIL ASIC, NTSC and PAL) \[7].
//!   - `GoldStar` GDO-101M / GDO-202M (`P60ARMCP`, MADAM + CLIO / ANVIL) \[9].
//!   - Sanyo TRY IMP-21J and Creative 3DO Blaster (ARM60 at 12.5 MHz, same Opera architecture)
//!     \[3]\[9].
//! - **SNES ST018** (*Hayazashi Nidan Morita Shogi 2*, epic #353): uses an `ARMv3`-class core
//!   configured little-endian (`BIGEND = 0`) at the SNES 21.477 MHz clock rate. The
//!   architectural `ARMv3` ISA, 26-bit/32-bit modes, and 2-bit Booth multiply rules in this
//!   header apply directly; ST018 pin strapping and SNES cartridge MMIO live in a separate
//!   plan (see U-1022).
//! - **Out of scope**: `ARMv4T` and Thumb state (see [`crate::armv4t`]), ARM600/ARM610
//!   on-chip CP15/cache/MMU (ARM60 has no internal CP15 \[1]), MADAM DMA arbitration and
//!   `SLTIME`/fence registers (S-MADAM), and CLIO interrupt/timer registers (S-CLIO-DSPP).
//!
//! # Overview
//!
//! The ARM60 is a standalone 100-pin MQFP packaging of the ARM6 (`ARMv3`) macrocell: a
//! 32-bit, fully static CMOS RISC microprocessor with a 32-bit address bus (`A[31:0]`), a
//! 32-bit bidirectional data bus (`D[31:0]`), a three-stage fetch/decode/execute pipeline,
//! and selectable endianness (`BIGEND`), address width (`PROG32`, `DATA32`), and data-abort
//! model (`LATEABT`) \[1] (official). Because the logic is fully static, the clock may be
//! held indefinitely in either phase with no state loss \[1] (official).
//!
//! On the 3DO, a 50.000 MHz system crystal feeds MADAM (or ANVIL on FZ-10), which divides it
//! by 2 to produce the 25.000 MHz system tick (`M25M`, 40 ns) and by 4 to supply the nominal
//! 12.500 MHz CPU clock (`MCLK`, 80 ns) on both NTSC and PAL consoles \[3]\[5]\[7] (official).
//! The video subsystem uses a separate crystal (49.09 MHz NTSC, 59.00 MHz PAL) \[7]\[9].
//! MADAM does not use the ARM60 `nWAIT` pin; instead it stretches the LOW phase of `MCLK`
//! directly in integer `M25M` ticks and deasserts `DBE` to tristate CPU write drivers during
//! DMA \[3]\[5]\[6]\[7] (official).
//!
//! Compared with `ARMv4T` ([`crate::armv4t`]), `ARMv3` on ARM60 has **no Thumb state** (no `T`
//! bit, no `BX`), **no halfword or signed byte/halfword transfers** (`LDRH`/`STRH`/`LDRSB`/
//! `LDRSH`), **no 64-bit long multiplies** (`UMULL`/`UMLAL`/`SMULL`/`SMLAL`), **no `System`
//! mode** (`11111`), **no 2-bit `MAS[1:0]` size bus** (only 1-bit `nBW` for byte vs word),
//! and a **2-bit Booth multiplier** taking up to 16 internal cycles (`1S + mI` for both `MUL`
//! and `MLA`) \[1] (official).
//!
//! ## Provenance and clean-room policy
//!
//! This specification was researched and written strictly in our own words from primary
//! documentation and pinned reference emulators: the Zarlink/GEC Plessey ARM60 Data Sheet
//! (`DS3553` Issue 4.2 \[1] and Issue 1.0 \[2]), the 1993 3DO Opera Hardware Specification
//! \[3] and Hardware Addresses \[4], the Panasonic FZ-1 Technical Guide \[5], FZ-1 Main Logic
//! Board schematic \[6], and FZ-10 EU Service Manual \[7], plus Opera libretro at pinned
//! commit `ad9d717a44076282f059830ddf52f716bbd844d2` \[8] (stock settings, no per-game hack
//! switches exposed, fixed `opera_random_seed` required for any trace) and MAME at pinned
//! commit `043dda967f580d5d926124c2f866b9e5ce46f663` \[9]\[10]. No source code, comments,
//! identifiers, tables, ROM bytes, or BIOS dumps were copied. Whoever read these sources may
//! also implement this component (`top-arm` `ARMv3` / I-ARM60 #582). It is written from this
//! header, `armv4t.rs`, and tests, with no reference code copied or transliterated.
//!
//! # Register / port map
//!
//! ## Physical registers and modes (37 registers: 31 general, 6 status)
//!
//! ```text
//! General registers (32-bit):
//!   R0-R7     unbanked (shared across all modes)
//!   R8-R12    shared by USR/SVC/ABT/IRQ/UND; private bank R8_fiq-R12_fiq in FIQ
//!   R13 (SP)  banked per mode: USR, FIQ, IRQ, SVC, ABT, UND (6 physical copies)
//!   R14 (LR)  banked per mode: USR, FIQ, IRQ, SVC, ABT, UND (6 physical copies)
//!   R15 (PC)  one; bits [1:0] read as 00 in 32-bit modes
//!
//! Status registers (32-bit):
//!   CPSR      one (accessible in all modes; control bits write-protected in USR)
//!   SPSR      five: SPSR_fiq, SPSR_irq, SPSR_svc, SPSR_abt, SPSR_und (none in USR)
//!
//! Valid CPSR.M[4:0] encodings on ARM60 (NO System mode 11111):
//!   32-bit modes (M4 = 1)           26-bit backward-compatible modes (M4 = 0)
//!   10000  USR32  unprivileged      00000  USR26  unprivileged, uses USR bank
//!   10001  FIQ32  FIQ bank + SPSR   00001  FIQ26  FIQ bank (no SPSR on 26-bit entry)
//!   10010  IRQ32  IRQ bank + SPSR   00010  IRQ26  IRQ bank (no SPSR on 26-bit entry)
//!   10011  SVC32  SVC bank + SPSR   00011  SVC26  SVC bank (no SPSR on 26-bit entry)
//!   10111  ABT32  ABT bank + SPSR   (no ABT26: aborts enter SVC26 when PROG32 = 0)
//!   11011  UND32  UND bank + SPSR   (no UND26: undef enters SVC26 when PROG32 = 0)
//!   All other M[4:0] patterns (including 11111) are invalid / unpredictable on ARM60.
//! ```
//!
//! ## PSR and 26-bit R15 bit layouts
//!
//! ```text
//! CPSR / SPSR (32-bit modes):
//!   31  30  29  28 | 27 ............... 8 | 7   6 | 5   | 4  3  2  1  0
//!    N   Z   C   V |       reserved       | I   F | res | M4 M3 M2 M1 M0
//!   (Bit 5 is reserved on ARMv3; there is NO Thumb T bit.)
//!
//! Combined R15 (26-bit modes only, M4 = 0):
//!   31  30  29  28 | 27  26 | 25 ........................ 2 | 1   0
//!    N   Z   C   V |  I   F |           PC[25:2]            | M1  M0
//! ```
//!
//! ## Exception vector table
//!
//! ```text
//! Vector       Exception         Priority   Mode (PROG32=1 / 0)  Saved R14        Return insn         Masks
//! 0x00000000   Reset             1 (high)   SVC32 / SVC26        old PC (note 10) --                  I=1 F=1
//! 0x00000004   Undefined / CP    6 (tie)    UND32 / SVC26        undef_pc + 4     MOVS PC, R14_und    I=1
//! 0x00000008   SWI               6 (tie)    SVC32 / SVC26        swi_pc + 4       MOVS PC, R14_svc    I=1
//! 0x0000000C   Prefetch Abort    5          ABT32 / SVC26        abort_pc + 4     SUBS PC, R14_abt,#4 I=1
//! 0x00000010   Data Abort        2          ABT32 / SVC26        abort_pc + 8     SUBS PC, R14_abt,#8 I=1
//! 0x00000014   Reserved / AddrE  2 (26-bit) --    / SVC26 (note 9) abort_pc + 8   SUBS PC, R14_svc,#8 I=1
//! 0x00000018   IRQ               4          IRQ32 / IRQ26        next_pc + 4      SUBS PC, R14_irq,#4 I=1
//! 0x0000001C   FIQ               3          FIQ32 / FIQ26        next_pc + 4      SUBS PC, R14_fiq,#4 I=1 F=1
//! ```
//!
//! ## External signals and 3DO board pin strapping
//!
//! ARM60 exposes a 1-bit `nBW` (Not Byte/Word) pin and has **no `MAS[1:0]` bus** (which was
//! introduced on ARM7TDMI for 16-bit Thumb/halfword cycles) \[1] (official). The internal ARM6
//! macrocell mode lines `nM[4:0]` appear on the block diagram but are not bonded out on the
//! 100-pin ARM60 package \[1] (official, §12 Table 31 p.115).
//!
//! ```text
//! Signal    Pin(s)   Dir  Function (active polarity)           FZ-1 (MADAM+CLIO) [6]   FZ-10 (ANVIL) [7]
//! A[31:0]   30..63*  O    32-bit byte address bus              A[31:0] -> MADAM        A[25:0],A31 -> ANVIL; A[30:26] NC
//! D[31:0]   72..5*   I/O  32-bit bidirectional data bus        D[31:0] <-> bus         D[31:0] <-> bus
//! MCLK      14       I    Memory clock (ph1 LOW, ph2 HIGH)     <- MADAM (stretched)    <- ANVIL (stretched)
//! nWAIT     15       I    Clock stretch enable (active LOW)    tied HIGH (+5V)         tied HIGH (+5V)
//! BIGEND    10       I    Endianness (1=Big, 0=Little)         tied HIGH (+5V)         tied HIGH (+5V)
//! PROG32    17       I    32-bit program space (1=32b, 0=26b)  tied HIGH (+5V)         tied HIGH (+5V)
//! DATA32    18       I    32-bit data space (1=32b, 0=26b)     tied HIGH (+5V)         tied HIGH (+5V)
//! LATEABT   16       I    Abort writeback (1=Late, 0=Early)    tied HIGH (+5V)         tied HIGH (+5V)
//! nFIQ      25       I    Fast interrupt request (active LOW)  <- CLIO FIRQ#           <- ANVIL FIRQB
//! nIRQ      24       I    Normal interrupt request (act LOW)   tied HIGH (+5V)         tied HIGH (+5V)
//! ABORT     23       I    Memory abort (active HIGH, ph1 end)  <- MADAM ABORT          <- ANVIL ABORT
//! nRESET    26       I    Processor reset (active LOW, >=2 ck) <- MADAM CPURES#        <- ANVIL CPURESB
//! nMREQ     21       O    Memory request (active LOW, ph1)     -> MADAM MREQ#          -> ANVIL MREQB
//! SEQ       22       O    Sequential next cycle (act HIGH,ph1) -> MADAM SEQ            -> ANVIL SEQ
//! nOPC      20       O    Opcode fetch (0=fetch, 1=data)       -> MADAM OPC#           NC
//! nBW       13       O    Transfer size (0=byte, 1=word; NO    -> MADAM BYTE#          -> ANVIL BYTEB
//!                         MAS[1:0] on ARM60)
//! nRW       19       O    Direction (0=read, 1=write)          -> MADAM READ#          -> ANVIL READB
//! nTRANS    29       O    Privilege (0=user, 1=privileged)     -> MADAM TRANS#         -> ANVIL TRANSB
//! LOCK      9        O    Atomic SWP lock (active HIGH)        -> MADAM LOCK           -> ANVIL LOCK
//! ABE       66       I    Address bus output enable (act HIGH) tied HIGH (+5V)         tied HIGH (+5V)
//! ALE       27       I    Address latch transparent (act HIGH) tied HIGH (+5V)         tied HIGH (+5V)
//! DBE       12       I    Data write driver enable (act HIGH)  <- MADAM DBE            <- ANVIL DBE
//! nCPI      11       O    Coprocessor instruction (act LOW)    -> MADAM CPI#           NC
//! CPA       6        I    Coprocessor absent (1=absent)        MADAM + 4.7k pull-up    tied HIGH (+5V)
//! CPB       28       I    Coprocessor busy (1=busy)            <- MADAM CPBUSY         tied HIGH (+5V)
//! TCK/TMS/  67..70   I    IEEE 1149.1 JTAG inputs              tied LOW (GND)          tied LOW (GND)
//! nTRST/TDI
//! TDO       71       O    IEEE 1149.1 JTAG output              NC                      NC
//! ```
//!
//! \* Pin spans include interleaved `VDD`/`VSS` pins on the 100-pin QFP package \[1]
//! (official, §12 Table 31).
//!
//! ## Big-endian 32-bit lane map and `top-bus` `CycleReq` contract
//!
//! Physical lanes on `D[31:0]` are numbered from MSB to LSB: lane 3 = `D[31:24]`, lane 2 =
//! `D[23:16]`, lane 1 = `D[15:8]`, lane 0 = `D[7:0]`. Let `mask4` be the 4-bit active-high
//! lane-enable nibble `[lane3, lane2, lane1, lane0]` (`0x8` = `D[31:24]` .. `0x1` = `D[7:0]`).
//!
//! ```text
//! Transfer   ARM60   top-arm   top-bus   A[1:0]   BIGEND=1 (3DO #573)        BIGEND=0 (GBA #480 / ST018)
//!            nBW     Size      Size               D[31:0] lane   mask4       D[31:0] lane   mask4
//! Byte       0       Byte (1)  Byte (1)  00       D[31:24] (B0)  1000 (0x8)  D[7:0]   (B0)  0001 (0x1)
//! Byte       0       Byte (1)  Byte (1)  01       D[23:16] (B1)  0100 (0x4)  D[15:8]  (B1)  0010 (0x2)
//! Byte       0       Byte (1)  Byte (1)  10       D[15:8]  (B2)  0010 (0x2)  D[23:16] (B2)  0100 (0x4)
//! Byte       0       Byte (1)  Byte (1)  11       D[7:0]   (B3)  0001 (0x1)  D[31:24] (B3)  1000 (0x8)
//! Halfword   (N/A)   Half (2)  Word (2)  0x       D[31:16]       1100 (0xC)  D[15:0]        0011 (0x3)
//! Halfword   (N/A)   Half (2)  Word (2)  1x       D[15:0]        0011 (0x3)  D[31:16]       1100 (0xC)
//! Word       1       Word (4)  Long (4)  any      D[31:0] (all)  1111 (0xF)  D[31:0] (all)  1111 (0xF)
//!
//! Closed form on top-bus::CycleReq:
//!   lanes_be(size, addr): Byte => 0x8 >> (addr & 3), Word => 0xC >> (addr & 2), Long => 0xF
//!   lanes_le(size, addr): Byte => 0x1 << (addr & 3), Word => 0x3 << (addr & 2), Long => 0xF
//!   (ARM60 emits only Byte and Long; Half/Word row applies to ARM7TDMI MAS[1:0]=01 only.)
//! ```
//!
//! ## Cycle types and instruction timing
//!
//! `(nMREQ, SEQ)` is driven one cycle ahead (during phase 1 of the preceding cycle) \[1]
//! (official, §5.1 Table 6 p.65):
//!
//! ```text
//! nMREQ  SEQ  Kind  Meaning
//!   0     0    N    Non-sequential memory access (address unrelated to prior cycle)
//!   0     1    S    Sequential memory access (same address as prior I/C, or +4 from N/S)
//!   1     0    I    Internal cycle (no memory transfer; A[31:0] holds next cycle's address)
//!   1     1    C    Coprocessor register transfer (data bus active, memory idle)
//! ```
//!
//! Incremental cycles per executed ARM60 instruction (condition false, including `NV`, costs
//! `1S`) \[1] (official, §7.1–§7.17 Tables 7–23 pp.75–88):
//!
//! ```text
//! Instruction class              Cycles (ARM60)          Notes
//! Data processing                1S                      +1I if register shift; +1S+1N if Rd=PC
//! MRS, MSR                       1S                      PC forbidden
//! MUL, MLA                       1S + mI                 1 <= m <= 16 from Rs (no +1I on MLA; note 2)
//! LDR, LDRB                      1S + 1N + 1I            +1S + 1N if Rd = PC
//! STR, STRB                      2N                      back-to-back N (data, then next fetch)
//! LDM (n registers)              nS + 1N + 1I            +1S + 1N if PC in list
//! STM (n registers)              (n-1)S + 2N             next fetch becomes N
//! SWP, SWPB                      1S + 2N + 1I            LOCK=1 during both N cycles
//! B, BL                          2S + 1N                 order: S wasted fetch, N target, S target+4
//! SWI, Reset/IRQ/FIQ/Abort       2S + 1N                 Table 15 p.82
//! Undefined / coprocessor absent 2S + 1N + 1I (Table 21) Table 23 prints 2S+1N (note 5, U-1018)
//! CDP (if CP present)            1S + bI                 b = busy-wait cycles (traps on 3DO)
//! LDC, STC (if CP present)       (n-1)S + 2N + bI        n = words transferred (traps on 3DO)
//! MRC (if CP present)            1S + bI + 1C            traps on 3DO
//! MCR (if CP present)            1S + (b+1)I + 1C        traps on 3DO
//! ```
//!
//! 3DO MADAM `M25M` (25 MHz, 40 ns) tick costs per stretched `MCLK` cycle \[3] (official,
//! §2.2.1 p.16, §2.4.4 p.28):
//!
//! ```text
//! Cycle / target                       M25M ticks   Notes
//! Sequential RAM read or write         2            1 nominal 12.5 MHz cycle (within DRAM/VRAM page)
//! Non-sequential RAM (page miss)       5            short non-seq 3 + 2-tick DEAD cycle on page change
//! Internal (I) or Coprocessor (C)      2            1 nominal cycle (1-tick I never shipped; §2.2.2)
//! MADAM registers (non-seq / seq)      5 / 2 min    hardware forces 64-word page breaks (§2.2.4)
//! CLIO registers (non-seq / seq)       5 / 3 min    waited interface
//! Hardware cycle after Internal        5            extended second tick for hardware pre-decode
//! ROM (0x0300_0000 or overlay)         35           8-to-32-bit converter (~1.4 us/word; SLTIME prog.)
//! SPORT read / write                   7 / 6        Special VRAM Function space
//! SlowBus short / long                 7 / 13       8-bit bus on D[7:0] (SLTIME programmable)
//! SWP locked pair                      15 dead-zone MADAM blocks DMA and forces page break (§2.4.4)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **ISA deltas against `ARMv4T` ([`crate::armv4t`]).** The ARM60 implements base `ARMv3`
//!    (not `ARMv3M`, not `ARMv4T`) \[1] (official):
//!    - **No Thumb state**: CPSR bit 5 is reserved (not `T`), and there is no `BX` instruction.
//!    - **No halfword or signed transfers**: `LDRH`, `STRH`, `LDRSB`, and `LDRSH` (bits 27:25 =
//!      `000`, bits 7 and 4 = `1`, bits 6:5 != `00`) do not exist. Big-endian software loads a
//!      halfword with `LDR` at offset `0` or `2` followed by `MOV Ra, Ra, LSR #16` or `ASR #16`
//!      \[1] (official, §4.15.6 p.64).
//!    - **No 64-bit long multiplies**: `UMULL`, `UMLAL`, `SMULL`, and `SMLAL` (bit 23 = `1` in
//!      multiply space) do not exist.
//!    - **No `System` mode**: `CPSR.M[4:0] = 11111` is invalid on ARM60; only the six 32-bit
//!      modes \[1] (official, §3.3 Table 2 p.12) and four 26-bit modes \[12] (official, Table
//!      8-1 p.A8-9) exist.
//!    - **Unallocated encodings**: The datasheet warns that certain undefined bit patterns in
//!      the `000` multiply/PSR space (explicitly citing a multiply encoding with bit 6 set to
//!      `1`) do **not** take the Undefined instruction trap on ARM60 silicon \[1] (official,
//!      §4.1 p.19). Only the dedicated `cond 011 ... 1 ....` space and absent coprocessor
//!      instructions are guaranteed to trap \[1] (official, §4.14 p.60, §6.6 p.73).
//!    - *Divergence*: MAME (`m_archRev == 3` for `ARM60`/`ARM60_BE`) gates halfword/signed
//!      loads and stores and 64-bit long multiplies on `m_archRev < 3` rather than `< 4`, so
//!      MAME erroneously executes `LDRH`/`STRH`/`LDRSB`/`LDRSH` and `UMULL`/`UMLAL`/`SMULL`/
//!      `SMLAL` on ARM60 \[10] (`arm7ops.cpp:2175-2182, 2204-2219`). Opera decodes only 32-bit
//!      `MUL`/`MLA` (`mask 0x0FC0_00F0 == 0x0000_0090`) and omits halfword/long-multiply/Thumb
//!      \[8] (`opera_arm.c:55-56, 1679`). Exact silicon decoding of unallocated `000`-space
//!      holes is recorded in U-1017.
//!
//! 2. **`MUL` and `MLA` (2-bit Booth multiplier, timing, operands, and `C` flag).** ARM60
//!    executes both `MUL` and `MLA` via a 2-bit Booth's algorithm with early termination on
//!    all-zero upper bits of `Rs` \[1] (official, §4.6 pp.34–35, §7.3 p.77):
//!    - **Cycle count**: **Both `MUL` and `MLA` take `1S + mI`** (unlike `ARMv4T`, where `MLA`
//!      costs an extra internal cycle `1S + (m+1)I`). In cycle 1, the ALU initialises the
//!      accumulator to `0` (`MUL`) or `Rn` (`MLA`) while loading `Rs` into the Booth shifter
//!      \[1] (official, §7.3 Table 9 p.77, §7.17 Table 23 p.88).
//!    - **Multiplier iteration count `m` (`1 <= m <= 16`)**:
//!      - `Rs == 0` or `Rs == 1`: `m = 1` (`1S + 1I`).
//!      - `2^(2m - 3) <= Rs <= 2^(2m - 1) - 1` for `2 <= m <= 15`: `1S + mI` (so `m = 2` for
//!        `2..=7`, `m = 3` for `8..=31`, `m = 4` for `32..=127`, ..., `m = 15` for
//!        `0x0800_0000..=0x1FFF_FFFF`).
//!      - `Rs >= 2^29` (`>= 0x2000_0000`, which includes all negative 2's-complement values
//!        because bit 31 = `1`): `m = 16` (`1S + 16I`, 17 cycles maximum). Early termination
//!        tests for all-zero remaining bits only, **not** all-ones \[1] (official, §4.6.3 p.35,
//!        §7.17 p.88).
//!    - *Timing divergences*: Opera computes `min(((max(bit_length(Rs), 1) + 5) >> 1) - 1, 16)`
//!      \[8] (`opera_arm.c:1601-1647, 1680-1681`, returning `1` when `Rs == 0`), which
//!      overcharges by `+1I` for `Rs = 0, 1` (`m = 2` instead of `1`) and for every odd
//!      bit-length range (`4..=7` gets `m = 3` instead of `2`, `16..=31` gets `m = 4` instead
//!      of `3`, etc.). MAME uses ARM7TDMI's
//!      8-bit signed early-termination formula (`m = 1..=4`, plus `+1I` on `MLA`) \[10]
//!      (`arm7ops.cpp:1319-1345`). The contract follows the official ARM60 datasheet (`1S + mI`,
//!      `m = 1..=16`).
//!    - **Operand restriction (`Rd == Rm`)**: `Rd` must not equal `Rm`, and `R15` is forbidden
//!      as any operand. If `Rd == Rm`, `MUL` produces **`0`** and `MLA` produces a meaningless
//!      result; `Rd == Rn` or `Rd == Rs` works normally \[1] (official, §4.6.1 p.34). Opera
//!      implements `Rd == Rm` as `0` for `MUL` and `Rn` for `MLA` \[8] (`opera_arm.c:1683-1695`);
//!      MAME ignores the restriction and computes `Rm * Rs (+ Rn)` \[10] (`arm7ops.cpp:1306-1325`).
//!    - **Flags (`S = 1`)**: `N` and `Z` are set from the 32-bit result, `V` is unaffected, and
//!      **`C` is set to a meaningless value** \[1] (official, §4.6.2 p.35). Both Opera \[8]
//!      (`opera_arm.c:1710-1711`) and MAME \[10] (`arm7ops.cpp:1329-1332`) leave `C` unchanged
//!      (consensus baseline). Exact 2-bit Booth carry residue on ARM60 silicon is tracked in
//!      U-1015.
//!
//! 3. **`SWP` and `SWPB`.** Executes a bus-locked read from `[Rn]` (cycle 2, `N`, `LOCK = 1`)
//!    followed by a bus-locked write of `Rm` to `[Rn]` (cycle 3, `N`, `LOCK = 1`), then an
//!    internal write of the read value to `Rd` (cycle 4, `I`, `LOCK = 0`) for `1S + 2N + 1I`
//!    \[1] (official, §4.9 pp.48–49, §7.8 Table 14 pp.81–82). Notice `LOCK` is officially HIGH
//!    across **both** the read and write cycles (resolving for ARM60 the question tracked for
//!    ARM7TDMI in U-1467). `Rd == Rm` is permitted; `R15` is forbidden. Big-endian byte
//!    extraction/replication and unaligned word rotation follow `LDR`/`STR` (note 11). A Data
//!    Abort on either access leaves `Rd` unmodified regardless of `LATEABT` \[1] (official,
//!    §4.9.3 p.49). On 3DO, MADAM blocks DMA across `LOCK` and inserts a page break, creating a
//!    15-tick DMA dead zone \[3] (official, §2.4.4 p.28).
//!
//! 4. **`MRS` and `MSR`.** Encoded in the `TST`/`TEQ`/`CMP`/`CMN` with `S = 0` slots \[1]
//!    (official, §4.5 pp.30–33):
//!    - `MRS Rd, CPSR|SPSR` (`cond 00010 P 001111 Rd 000000000000`; bit 22 `P = 0` CPSR,
//!      `1` SPSR).
//!    - `MSR CPSR|SPSR, Rm` (`cond 00010 P 101001 1111 00000000 Rm`; bit 22 `P = 0` CPSR,
//!      `1` SPSR; writing flag + control bits; bits 19:16 = `1001`).
//!    - `MSR CPSR_flg|SPSR_flg, Rm|#imm` (`cond 00 I 10 P 101000 1111 <op2>`; bit 22
//!      `P = 0` CPSR, `1` SPSR; writing only bits `31:28`; bits 19:16 = `1000`).
//!    - In User mode (`USR32` or `USR26`), control bits `7:0` are write-protected: `MSR CPSR, Rm`
//!      updates only `N,Z,C,V`. Accessing `SPSR` in User mode is forbidden because User mode has
//!      no `SPSR`; `R15` is forbidden as source or destination \[1] (official, §4.5.1 p.30).
//!      Reserved bits `27:8` and `5` are unimplemented and software must preserve them via
//!      read-modify-write \[1] (official, §4.5.2 p.32).
//!    - *Divergences*: Opera masks CPSR/SPSR writes to `0xF000_00DF`, forces bit 4 = `1`
//!      (`0x10`) in `CPSR` (disallowing 26-bit modes), and accesses an unused `SPSR[0]` slot if
//!      User mode executes `MRS`/`MSR` on `SPSR` \[8] (`opera_arm.c:695-715, 1278-1293`). MAME
//!      implements all four `ARMv4` field-mask bits `19:16` (`f/s/x/c`), writes bit 27 (`Q`) on
//!      `f` (flagged as a TODO in MAME), returns `CPSR` on User-mode `MRS SPSR`, ignores
//!      User-mode `MSR SPSR`, and permits `MSR CPSR_c` to clear `M[4]` into a 26-bit mode \[10]
//!      (`arm7ops.cpp:976-1046`). See U-1017 and U-1022.
//!
//! 5. **Coprocessor instructions (`LDC`, `STC`, `CDP`, `MCR`, `MRC`) and Undefined trap.**
//!    ARM60 has **no internal coprocessor** (specifically no CP15; the datasheet notes CP15 is
//!    an ARM610 feature) \[1] (official, §4.13 p.57, §6.0 pp.71–73). Whenever a coprocessor or
//!    explicit Undefined (`cond 011 ... 1 ....`) instruction passes its condition, ARM60 drives
//!    `nCPI` LOW and samples external `CPA` and `CPB` on the rising edge of `MCLK`. When `CPA`
//!    remains HIGH, ARM60 aborts the handshake and takes the Undefined Instruction trap at
//!    `0x0000_0004` (`UND32`, `R14_und = pc + 4`, `SPSR_und = CPSR`, `I = 1`) \[1] (official,
//!    §3.4.5 p.15, §6.1.1 p.71).
//!    - On 3DO, no ARM coprocessor is fitted: the Opera Math Engine is MADAM MMIO, not an ARM
//!      coprocessor \[3] (official, §3.17 p.91). FZ-1 pulls `CPA` HIGH via 4.7 kOhm (`R126`);
//!      FZ-10 straps both `CPA` and `CPB` directly to `+5V` \[6]\[7] (official). Every executed
//!      coprocessor instruction on 3DO therefore traps to `0x04`.
//!    - *Divergences*: MAME's `arm60_cpu_device` erroneously intercepts `MRC`/`MCR` for CP15
//!      (returning ID `0x4156_0600` and `COPRO_CTRL`) instead of trapping \[10]
//!      (`arm7.cpp:564, 577-615`). Opera traps all coprocessor opcodes to `0x04` \[8]
//!      (`opera_arm.c:1923-1931`).
//!    - *Cycle-count discrepancy*: Datasheet Table 21 (p.87) lists **4 cycles** (`2S + 1N + 1I`:
//!      cycle 1 S-fetch with `nCPI = 0`, cycle 2 I-cycle with `nCPI = 1`, cycle 3 N-fetch `0x04`,
//!      cycle 4 S-fetch `0x08`), whereas Table 23 (p.88) summarises `SWI, trap` as `2S + 1N` (3
//!      cycles), which Opera charges \[8] (`opera_arm.c:1795, 1929`). Tracked in U-1018.
//!
//! 6. **`TEQ`, `TST`, `CMP`, `CMN` with `Rd = R15` (`TEQP`/`TSTP`/`CMPP`/`CMNP`).**
//!    - In **32-bit modes**, the datasheet forbids `TEQP`-class forms in new code and specifies
//!      their actual effect: in a privileged mode they copy `SPSR_<mode>` to `CPSR` (without
//!      writing `R15` or flushing the pipeline), and in User mode they *"do nothing"* \[1]
//!      (official, §4.4.6 p.28).
//!    - In **26-bit modes**, they update `N,Z,C,V` (all modes) and `I,F,M[1:0]` (privileged modes
//!      only) from bits `[31:26, 1:0]` of the ALU result without altering `PC[25:2]` \[2]\[10]
//!      (consensus).
//!    - *Divergences*: Opera never performs the `SPSR -> CPSR` transfer on `TST`/`TEQ`/`CMP`/
//!      `CMN` with `Rd = 15`, always updating `N,Z,C,V` instead \[8] (`opera_arm.c:1330-1344,
//!      1775-1780`). MAME copies `SPSR -> CPSR` in privileged 32-bit modes, leaves ALU flags
//!      updated in User mode (matching `ARMv4T` vectors rather than literal "do nothing"), and
//!      erroneously deducts 2 extra pipeline-refill cycles \[10] (`arm7ops.cpp:1254-1286`). See
//!      U-1017.
//!
//! 7. **`LDM` and `STM` (`^` / `S` bit, base writeback, alignment, and hazards).** Registers
//!    always transfer lowest-numbered at lowest address regardless of `IA`/`IB`/`DA`/`DB` \[1]
//!    (official, §4.8.2 pp.41–44).
//!    - **`S = 1` (`^`)**: On `LDM` with `R15` in the list, `SPSR_<mode>` is copied to `CPSR`
//!      atomically with loading `R15` (privileged 32-bit modes; in 26-bit modes PSR bits load
//!      from the `R15` word). On `LDM` without `R15`, or `STM` with or without `R15`, the User
//!      register bank is transferred; `W = 1` (base writeback) shall not be used in this form,
//!      and a banked register must not be read on the cycle immediately following a user-bank
//!      `LDM` \[1] (official, §4.8.4 p.44). (If `W = 1` is encoded anyway, Opera writes back to
//!      the User bank \[8] (`opera_arm.c:927, 998`), whereas MAME writes back to the current
//!      bank \[10] (`arm7ops.cpp:1505`); see U-1017.)
//!    - **Base register `Rn` in list with `W = 1`**: Base writeback commits at the end of cycle
//!      2 while `STM` outputs its first register at the start of cycle 2. Therefore `STM` stores
//!      the **unchanged** base when `Rn` is the lowest-numbered register in the list, and the
//!      **modified** base when `Rn` is second or later \[1] (official, §4.8.6 p.45). `LDM`
//!      overwrites the written-back base with the loaded word unless a Data Abort occurs, in
//!      which case ARM60 restores the modified base in its final cycle so the abort handler can
//!      reverse it \[1] (official, §4.8.7 p.45).
//!    - **Empty register list (`rlist == 0`)**: Forbidden \[1] (official, §4.8.1 p.41); silicon
//!      behaviour (whether `R15` transfers and base shifts by `+/-0x40` as on ARM7TDMI) is
//!      tracked in U-1017.
//!    - **Unaligned base (`Rn[1:0] != 0`)**: Ignored by ARM60 internally (words are not
//!      rotated), but `Rn[1:0]` appears on `A[1:0]` and may be inspected by MADAM (note 11)
//!      \[1] (official, §4.8.3 p.42).
//!
//! 8. **`R15` pipeline offset and `Cond = 1111` (`NV`).**
//!    - Normal reads of `R15` (data processing without register shift, `B`/`BL`, `LDR`/`STR`
//!      base, `LDC`/`STC` base) see `instruction_address + 8` \[1] (official, §4.3, §4.4.5,
//!      §4.7.4, §4.12.4).
//!    - Data processing with a **register-specified shift** reads `R15` as
//!      `instruction_address + 12` because the shift-latch cycle advances prefetch \[1] (official, §4.4.5 p.28).
//!    - **`STR R15`**, **`STM {..., R15}`**, and **`MCR` with `Rd = R15`** officially store
//!      **`instruction_address + 12`** on ARM60 (not implementation-defined as in `ARMv4T`) \[1]
//!      (official, §4.7.4 p.38, §4.8.1 p.41, §4.13.3 p.58).
//!    - Data-processing instructions writing `R15` cost `2S + 1N` (`+1I` with register shift)
//!      \[1] (official, §4.4.7 p.29, §7.2 Table 8 p.76; note that Table 23 p.88 contains a
//!      printed typo `+1I + 1N` instead of `+1S + 1N`).
//!    - Condition code `1111` (`NV`, Never) never executes on ARM60 and consumes `1S` \[1]
//!      (official, §4.2 p.20, §7.16 p.87).
//!
//! 9. **26-bit vs 32-bit address modes (`PROG32`, `DATA32`) and 3DO board strapping.**
//!    - `PROG32 = 1` selects 32-bit exception entry (`USR32`..`UND32`, 32-bit PC on `A[31:0]`,
//!      separate `CPSR`/`SPSR`); `PROG32 = 0` selects legacy 26-bit exception entry
//!      (`USR26`/`FIQ26`/`IRQ26`/`SVC26`, fetches on `A[25:0]`, PSR packed in `R15[31:26, 1:0]`)
//!      \[1]\[10] (official / consensus).
//!    - `DATA32 = 1` permits full 32-bit data addresses on `A[31:0]`; `DATA32 = 0` restricts
//!      data accesses to `A[25:0]` (`0x0000_0000..=0x03FF_FFFF`) and raises an **Address
//!      Exception** at vector `0x0000_0014` (same priority as Data Abort, entering `SVC`) if any
//!      bit in `addr[31:26]` is non-zero \[1]\[10] (official / consensus, `arm7core.hxx:145-153`).
//!    - Even with `PROG32 = 1` and `DATA32 = 1`, privileged software can enter a 26-bit mode via
//!      `MSR CPSR_c` with `M[4] = 0`; any subsequent exception returns to a 32-bit mode because
//!      `PROG32 = 1` \[12] (official, §A8.5.1 p.A8-10). Version 3 must support the 26-bit modes;
//!      a processor without them, such as the ARM7TDMI, reads `M[4]` as `1` and ignores writes
//!      to it \[12] (official, §A8.5 p.A8-9).
//!    - On Panasonic FZ-1 \[6] and FZ-10 \[7] schematics, `PROG32`, `DATA32`, `BIGEND`,
//!      `LATEABT`, `nWAIT`, `nIRQ`, `ALE`, and `ABE` are all hard-wired HIGH (`+5V`), and JTAG
//!      inputs (`TCK`, `TMS`, `nTRST`, `TDI`) are tied LOW (`GND`) (official). `GoldStar`
//!      GDO-101M/202M, Sanyo TRY IMP-21J, and Creative 3DO Blaster follow the same Opera
//!      architecture (`PROG32 = DATA32 = BIGEND = 1`, `LATEABT = 1` inferred; see U-1019).
//!      Notice FZ-10 routes `A[25:0]` and `A[31]` to ANVIL while leaving `A[30:26]` unconnected
//!      \[7] (official), whereas FZ-1 routes all `A[31:0]` to MADAM \[6] (official). Portfolio OS
//!      and known 3DO titles run exclusively in 32-bit modes (consensus; see U-1022).
//!
//! 10. **Exceptions, priorities, `LATEABT = 1`, and 3DO soft reset.**
//!     - Priority order (highest first): **Reset > Data Abort (or 26-bit Address Exception) > FIQ
//!       \> IRQ > Prefetch Abort > Undefined / SWI** (mutually exclusive) \[1] (official, §3.4.7
//!       p.16). If Data Abort and an enabled FIQ coincide, ARM60 enters Data Abort first and
//!       immediately vectors to FIQ so the fault is not lost \[1] (official, §3.4.7 p.16).
//!     - **Prefetch Abort** marks the prefetched word invalid and traps only if that instruction
//!       actually reaches execute (a taken branch ahead of it suppresses the abort) \[1]
//!       (official, §3.4.3 p.14).
//!     - **Data Abort and `LATEABT = 1`**: Because both FZ-1 \[6] and FZ-10 \[7] strap `LATEABT`
//!       HIGH (official), an aborted `LDR` or `STR` **commits its modified base register**
//!       (post-indexed or pre-indexed with `W = 1`), and the abort handler must unwind it; `Rd`
//!       is never modified on an aborted `LDR`. With `LATEABT = 0` (Early Abort), base writeback
//!       is suppressed. `LATEABT` does not affect `LDM`/`STM` (always run to completion, stop
//!       overwriting registers after the fault so `R15` is preserved, and restore the modified
//!       base if `W = 1`), `SWP` (no writeback), or `LDC`/`STC` (base writeback occurs) \[1]
//!       (official, §3.4.3 p.14, §4.7.6 p.39, §4.8.7 p.45, §4.9.3 p.49, §4.12.5 p.55).
//!       *Divergence*: MAME's 3DO driver calls `set_config_pins(true, true)` for `PROG32` and
//!       `DATA32` but never sets `COPRO_CTRL_LATE_ABORT` \[9] (`3do.cpp:569, 593`), leaving MAME
//!       in Early Abort mode; Opera skips base writeback on aborted `LDR`/`STR` \[8]
//!       (`opera_arm.c:1851-1895`). The hardware contract is `LATEABT = 1` on 3DO (U-1019).
//!     - **Reset (`nRESET`) and CLIO soft/DIPIR reset**: When `nRESET` goes LOW (for >= 2 `MCLK`
//!       cycles; MADAM pulses `CPURES#` for 4 `MCLK` cycles on `DIAG-RESTART`/`SOFT-RESET` \[3]
//!       §6.1 p.111), ARM60 abandons the current instruction and performs dummy incrementing word
//!       fetches. On release (`nRESET` HIGH for >= 1 cycle), it copies current PC and CPSR into
//!       `R14_svc` and `SPSR_svc` (architecturally undefined on cold reset), forces `SVC32` with
//!       `I = 1, F = 1`, and fetches from `0x0000_0000` (ROM overlay active) \[1] (official,
//!       §3.5 p.17). Portfolio's DIPIR path relies on `R14_svc` and `SPSR_svc` capturing the
//!       interrupted PC and CPSR across a CLIO soft reset \[8] (`opera_arm.c:829-852`,
//!       single-source Opera; tracked in U-1021).
//!     - **Rejected Opera hack**: Opera skips execution whenever opcode `0xE510_1810`
//!       (`LDR R1, [R0, #-0x810]`) is encountered with `CPSR == 0x8000_0093` \[8]
//!       (`opera_arm.c:1671-1672`). That is a legacy `FreeDO` workaround for unmodelled aborts and
//!       is **not** part of the ARM60 contract.
//!
//! 11. **Unaligned accesses in big-endian mode (CPU rotation vs MADAM `BWACC`).**
//!     - **ARM60 silicon**: The CPU never generates an internal alignment trap; it always drives
//!       the computed `A[31:0]` (with `A[1:0]` intact) on the address bus \[1] (official, §4.7.3
//!       p.38, §4.8.3 p.42). For a word `LDR` or word `SWP` read in `BIGEND = 1` mode, the
//!       memory returns the aligned 32-bit word `[B0, B1, B2, B3]` (`B0` on `D[31:24]` .. `B3`
//!       on `D[7:0]`), and ARM60 rotates that word **right by `8 * (addr & 3)` bits** — the same
//!       barrel-shifter rotation as little-endian, yielding big-endian byte placement:
//!       - `A[1:0] = 00`: `ROR 0`  -> `[B0, B1, B2, B3]` (`B0` in `31:24`, halfword `B0:B1` in `31:16`)
//!       - `A[1:0] = 01`: `ROR 8`  -> `[B3, B0, B1, B2]` (`B1` in `15:8`)
//!       - `A[1:0] = 10`: `ROR 16` -> `[B2, B3, B0, B1]` (`B2` in `31:24`, halfword `B2:B3` in `31:16`)
//!       - `A[1:0] = 11`: `ROR 24` -> `[B1, B2, B3, B0]` (`B3` in `15:8`)
//!
//!       Word `STR`, `LDM`, and `STM` do **not** rotate data (`Rd[31]` always maps to `D[31]`)
//!       \[1] (official, §4.7.3 p.38, §4.8.3 p.42).
//!     - **3DO MADAM divergence (`BWACC`)**: The 1993 Opera Hardware Specification forbids
//!       unaligned word accesses and specifies that MADAM aborts any word access (`nBW = 1`) with
//!       `A[1:0] != 0`, setting `AbortBits` bit 12 (`BWACC`) \[3]\[4] (official, spec §2.3.0.0
//!       p.19, §2.4.1 p.27, hw-addr p.14). Yet both Opera \[8] (`opera_arm.c:1589-1590,
//!       1844-1848`) and MAME \[9]\[10] (`arm7.cpp:2846-2854`, `3do_madam.cpp`) never assert
//!       `BWACC` and instead let ARM60 rotate unaligned `LDR`/`SWP` words (consensus baseline).
//!       The CPU core therefore **always presents the unmasked `addr` on the bus** and applies
//!       `word.rotate_right(8 * (addr & 3))` on `LDR`/`SWP` when the bus returns `Ok`, or takes
//!       Data Abort when the bus returns `BusError`; whether retail MADAM/ANVIL silicon asserts
//!       `BWACC` is tracked in U-1016.
//!
//! 12. **Bus timing, `MCLK` stretching, merged `I-S`, and signal sampling edges.**
//!     - **Clock stretching**: On 3DO, `nWAIT` is tied HIGH; MADAM stretches the LOW phase
//!       (phase 1) of `MCLK` directly \[1]\[3]\[5]\[6]\[7] (official). Because `ABORT` must be
//!       set up prior to the rising edge of `MCLK` (`Tabts = 5 ns`, `Tabth = 3 ns`), stretching
//!       phase 1 gives MADAM time to decode protection/fence faults and pulse `ABORT` within the
//!       faulting cycle \[1]\[3] (official, §5.4 p.68, §5.6 p.69, Fig 45 p.109; Opera spec §2.4.1
//!       p.26).
//!     - **Merged `I-S` cycles**: During an `I` or `C` cycle followed by an `S` cycle, `A[31:0]`
//!       already carries the `S` cycle's address, allowing a DRAM controller to start the access
//!       early \[1] (official, §5.1 Fig 30 p.67). Whether MADAM/ANVIL exploits merged `I-S` and
//!       how odd 5-tick `N` cycles align to `M25M` ticks are tracked in U-1020.
//!     - **Interrupt sampling and latency**: `nFIQ` and `nIRQ` are active-low, level-sensitive,
//!       and pass through an internal 1-cycle synchroniser (`Tsyncmin = 2`, `Tsyncmax = 3` ARM
//!       cycles; `Tirs`/`Tirm = 4–6 ns` to falling `MCLK`) \[1] (official, §3.4.1 p.13, §3.4.8
//!       p.17, Fig 45 p.109). ARM60 checks the synchroniser output at instruction boundaries,
//!       giving 4 ARM cycles minimum and 28 ARM cycles worst-case FIQ latency (`Tsyncmax` 3 +
//!       16-reg `LDM PC` 20 + Data Abort entry 3 + FIQ entry 2) \[1] (official, §3.4.8 p.17).
//!       On 3DO, `FIRQ#` is constrained not to change while `MCLK` is HIGH \[3] (official, §3.11
//!       p.69).
//!     - *Emulator timing divergences*: Opera rounds 5-tick `N` cycles up to 6 ticks (3 ARM
//!       cycles) and charges **0 cycles** on FIQ entry \[8] (`opera_arm.c:111-118, 1940-1951`).
//!       MAME uses a fixed 12.5 MHz ARM7 cycle counter with no MADAM DRAM/ROM/CLIO wait-state
//!       stretching \[9]\[10].
//!
//! 13. **Big-endian lane decoding contract for `crates/top-bus` (M-GBA #480 and M-3DO #573).**
//!     - **Size mapping**: `top-arm::bus::Size::{Byte, Half, Word}` maps 1-to-1 to
//!       `top-bus::Size::{Byte, Word, Long}` (note the Motorola naming in `top-bus`: `Word` =
//!       16-bit, `Long` = 32-bit). ARM60 emits **only** `Byte` (`nBW = 0`) and
//!       `top-arm::bus::Size::Word` / `top-bus::Size::Long` (`nBW = 1`), never 16-bit
//!       `top-arm::bus::Size::Half` / `top-bus::Size::Word`.
//!     - **Address and payload invariants**:
//!       1. `CycleReq::addr` carries the exact unmasked `A[31:0]` (low bits `A[1:0]` preserved
//!          for byte lane decode, `BWACC` checks, and pin-accurate observers).
//!       2. `CycleReq::data` (write) and `Cycle::data` (read) are always **right-justified in
//!          the low `size` bytes** (`bits 7:0` for `Byte`, `bits 31:0` for `Long`), matching
//!          ADR-0002 §4.2 and [`crate::bus::Bus`].
//!       3. **Word-invariant bus**: A 32-bit word transfer places `word[31:24]` on `D[31:24]`
//!          and `word[7:0]` on `D[7:0]` in both endiannesses. In byte-addressed RAM stored in
//!          guest byte order, big-endian (`BIGEND = 1`) loads/stores 32-bit words with
//!          `from_be_bytes` / `to_be_bytes` at `addr & !3`, and bytes directly at `addr`.
//!       4. **Physical byte write replication (`STRB`)**: ARM60 replicates `val & 0xFF` four
//!          times across `D[31:0]` (`val * 0x0101_0101`), and MADAM decodes `A[1:0]` via
//!          `lanes_be(Size::Byte, addr) = 0x8 >> (addr & 3)` to strobe only the addressed byte
//!          column (`D[31:24]` at `00` .. `D[7:0]` at `11`) \[1]\[3] (official).
//!       5. **32-bit register byte reads (`LDRB`) and writes (`STRB`)**: Memory/registers may
//!          ignore `nBW = 0` on reads and drive the full 32-bit word on `D[31:0]`; ARM60
//!          extracts the lane selected by `lanes_be` (`(word >> (8 * (3 - (addr & 3)))) & 0xFF`)
//!          \[1] (official, §5.2 p.66). Byte writes to MADAM/CLIO registers are illegal (trigger
//!          `BITE` abort per \[3] §2.4.1 p.27; see U-1019).
//!       6. **`SlowBus` / NVRAM (`0x0310_0000..=0x031F_FFFF`)**: Wired to the 8-bit low lane
//!          `D[7:0]` (lane 0 in D-index numbering here — the same physical wire as big-endian
//!          byte lane 3, `A[1:0] = 11`, in byte-offset numbering in `tdo::pbus`). Word reads
//!          return the byte in bits `7:0` with bits `31:8` zeroed \[3] (official, §2.3.1 p.21);
//!          byte accesses hit `A[1:0] = 11` \[8]\[9] (`opera_arm.c:2191, 2219`, `3do.cpp:161`).
//!     - **Seam extensions bridging #480 (GBA LE) and #573 (3DO BE)**: Extending `top-bus` for
//!       32-bit ARM masters requires (a) 4-lane strobe helpers `lanes_be(&self) -> u8` and
//!       `lanes_le(&self) -> u8` alongside existing 16-bit `strobes()`, (b) carrying the
//!       sequentiality hint (`SEQ` / `nMREQ`) and privilege (`nTRANS`) on the request or bus
//!       adapter so GBA wait-state/prefetch logic and MADAM page-mode/fence logic both observe
//!       the real pins, and (c) surfacing `CycleStatus::BusError` back to `top-arm::Bus` so
//!       `top-arm` can model Prefetch Abort and `LATEABT` Data Abort (resolving U-1462 for
//!       `top-arm` as well).
//!
//! 14. **Conformance material (`SingleStepTests/ARM7TDMI` inclusion / exclusion).** The 45
//!     `v1/*.json.bin` files pinned in `crates/top-arm/tests/vectors.sha256` \[11] (generated
//!     from little-endian ARM7TDMI / `NanoBoyAdvance`, no cycle counts, no aborts) partition as
//!     follows for `ARMv3` cross-checking:
//!     - **Excluded unconditionally — 25 Thumb files**: all `thumb_*.json.bin` files (no Thumb
//!       state in `ARMv3`).
//!     - **Excluded unconditionally — 4 ARMv4T-only ARM files**:
//!       - `arm_bx.json.bin` (`BX` is `ARMv4T` only),
//!       - `arm_ldrh_strh.json.bin` (halfword transfers are `ARMv4` only),
//!       - `arm_ldrsb_ldrsh.json.bin` (signed byte/halfword transfers are `ARMv4` only),
//!       - `arm_mull_mlal.json.bin` (64-bit long multiplies are `ARMv3M`/`ARMv4` only).
//!     - **Included as filtered architectural cross-checks — 16 ARM-state files** (run with the
//!       `ARMv3` core configured `BIGEND = 0, PROG32 = 1, DATA32 = 1`):
//!       `arm_b_bl`, `arm_cdp`, `arm_data_proc_immediate`, `arm_data_proc_immediate_shift`,
//!       `arm_data_proc_register_shift`, `arm_ldm_stm`, `arm_ldr_str_immediate_offset`,
//!       `arm_ldr_str_register_offset`, `arm_mcr_mrc`, `arm_mrs`, `arm_msr_imm`, `arm_msr_reg`,
//!       `arm_mul_mla`, `arm_stc_ldc`, `arm_swi`, `arm_swp` (the three coprocessor files verify
//!       the absent-coprocessor `0x04` Undefined trap).
//!     - **Mandatory per-case filters within those 16 files**:
//!       1. Skip any case whose initial or final `CPSR` uses `System` mode (`M[4:0] == 0x1F`),
//!          `T = 1` (`CPSR[5]`), a 26-bit mode (`M[4] == 0`), or any reserved mode pattern
//!          outside `{0x10, 0x11, 0x12, 0x13, 0x17, 0x1B}`.
//!       2. In `arm_mul_mla`: mask `CPSR.C` (bit 29; U-1015 / U-1463) and skip `Rd == Rm`
//!          cases (ARM60 produces `0` for `MUL`, unlike ARM7TDMI).
//!       3. In `arm_msr_imm` / `arm_msr_reg`: skip cases setting `s`/`x` field-mask bits
//!          (`bits 18:17 != 00`), writing `CPSR[5]` (`T`), or writing `CPSR` control bits with
//!          `M[4] = 0` from a privileged mode. The vectors show `M[4]` forced to `1`; ARM60
//!          enters the 26-bit mode instead (note 9).
//!       4. Skip every data-processing case with `Rd = 15, S = 1` in User mode (U-1017): the
//!          vectors write the ALU flags, but ARM60 only moves `SPSR` to `CPSR` in this form and
//!          User mode has no `SPSR`. For `TEQP`/`TSTP`/`CMPP`/`CMNP` the datasheet states that
//!          nothing happens \[1] (official, §4.4.6 p.28); for the opcodes that write `R15` it
//!          only forbids the form \[1] (official, §4.4.4 p.28), and the core writes `R15` and
//!          keeps `CPSR`. Also skip empty
//!          `LDM`/`STM` register lists (`rlist == 0`), and `R15`-as-base/destination
//!          unpredictable corners (`armv4t.rs` note 18 / U-1017).
//!       5. Ignore the read-cycle `LOCK` bit difference in `arm_swp` (ARM60 officially locks
//!          both read and write cycles; vectors mark only write; note 3).
//!     - **Dedicated ARM60 unit tests required in I-ARM60 (#582)** (not covered by \[11]):
//!       big-endian byte lane selection and unaligned `LDR`/`SWP` right-rotation (`BIGEND = 1`),
//!       2-bit Booth `MUL`/`MLA` cycle counts (`1S + mI`, `m = 1..=16`, negative `Rs` = 16),
//!       `LATEABT = 1` vs `LATEABT = 0` Data Abort and Prefetch Abort, 26-bit mode operation and
//!       Address Exception (`0x14`), `nRESET` soft-reset `R14_svc`/`SPSR_svc` preservation, FIQ/
//!       IRQ priorities, and rejection of `ARMv4`-only encodings.
//!
//! # Known unknowns
//!
//! - U-1015: Exact `CPSR.C` flag value left by `MULS` and `MLAS` on ARM60 2-bit Booth silicon.
//! - U-1016: Whether retail MADAM (RED/GREEN) and ANVIL silicon assert `ABORT` (`BWACC`,
//!   `AbortBits` bit 12) on unaligned word accesses or allow ARM60 big-endian `LDR` rotation.
//! - U-1017: ARM60 silicon behaviour on unallocated `000`-space / `ARMv4` encodings (multiply
//!   holes, `BX`, `System` mode), empty `LDM`/`STM` lists, `MLA` with `Rd == Rm`, User-mode
//!   `SPSR`, `TEQP` and `MOVS PC`-class forms, and `MSR` `s`/`x` field bits.
//! - U-1018: Undefined instruction / absent-coprocessor trap cycle count (`2S + 1N + 1I` in
//!   datasheet Table 21 vs `2S + 1N` in Table 23 and Opera).
//! - U-1019: `LATEABT` pin strapping on non-Panasonic 3DO boards (`GoldStar`, Sanyo, Creative)
//!   and MADAM `BITE` byte-write-to-hardware abort enforcement.
//! - U-1020: Exact `M25M` tick lengths of MADAM/ANVIL-stretched `N`, `S`, `I`, and `SWP`
//!   cycles, merged `I-S` optimization, odd-tick phase alignment, and `nFIQ` synchroniser edges.
//! - U-1021: Exact `R14_svc` and `SPSR_svc` values latched by ARM60 across MADAM `CPURES#`
//!   assertion during CLIO soft reset and DIPIR reset.
//! - U-1022: Whether any 3DO BIOS or retail software ever switches into a 26-bit mode via `MSR`,
//!   and the exact `PROG32`/`DATA32`/`LATEABT` pin strapping of the SNES ST018 `ARMv3` core.
//!
//! # References
//!
//! 1. Zarlink Semiconductor (licensed from Advanced RISC Machines Ltd), *ARM60 Data Sheet*
//!    (`P60ARM-B/IG/GP1N`, `GP1Q`, `GPFR`), `DS3553` Issue 4.2, October 2001 (archived at
//!    `https://3dodev.com/_media/documentation/hardware/arm60_datasheet_-_zarlink_semiconductor.pdf`).
//!    Opened first-hand: §2.0 Signal Description (pp.5–8), §3.0 Programmer's Model (pp.9–17),
//!    §4.0 Instruction Set (pp.19–64), §5.0 Memory Interface (pp.65–69), §6.0 Coprocessor
//!    Interface (pp.71–73), §7.0 Instruction Cycle Operations (pp.75–88), §8.0 Boundary Scan
//!    (pp.89–100), §10.0 AC Parameters (pp.105–112), §12.0 Pinout (p.115).
//! 2. GEC Plessey Semiconductors / VLSI Technology, *ARM60 Data Sheet* (`DS3553` Issue 1.0,
//!    August 1992, and VLSI ARM60 datasheet; archived at
//!    `https://3dodev.com/documentation/hardware/opera/arm`).
//! 3. New Technologies Group / The 3DO Company, *Opera Hardware Specification*, 18 August 1993
//!    (rev. 11/16/93; archived in `trapexit/3do-docs`,
//!    `hardware/general/opera_-_specification_1993-08-18_.pdf`). Opened first-hand: §2.2.1–2.2.4
//!    CPU clocks and latencies (pp.16–18), §2.3.0.0 Big-Endian (p.19), §2.3.1 System Address
//!    Map (pp.20–22), §2.4 Access Protection / Abort / LOCK (pp.25–28), §3.1.2 ARM Interface
//!    (p.34), §3.11 CPU Interrupts (pp.69–72), §3.17 Coprocessor Cycles (p.91), §6.0 Reset
//!    Process (pp.110–115).
//! 4. The 3DO Company, *Opera Hardware Addresses*, 20 October 1993 (rev. 11/16/93; archived in
//!    `trapexit/3do-docs`, `hardware/general/opera_-_hardware_addresses_1993-10-20_.pdf`). Opened
//!    first-hand: `AbortBits` (`0x0020`, bit 12 `BWACC`, bit 9 `BITE`, p.14).
//! 5. Matsushita Electric Industrial Co., *Panasonic REAL FZ-1 Technical Guide (US)* (archived
//!    in `trapexit/3do-docs`, `hardware/manuals/panasonic_fz-1_-_technical_guide_us.pdf`).
//!    Opened first-hand: §3-1-2 CPU and System ASICs (MADAM clock stretching and `DBE`).
//! 6. Matsushita Electric Industrial Co., *Panasonic FZ-1 Service Manual Supplement — Main Logic
//!    Board* (archived in `trapexit/3do-docs`,
//!    `hardware/manuals/panasonic_fz-1_-_service_manual_supplement_-_main_logic_board.pdf`).
//!    Opened first-hand: schematic p.9 (`IC100 DA86C06020XV` and `IC120 MN7A020UDA` pin wiring).
//! 7. Matsushita Electric Industrial Co., *Panasonic FZ-10 Service Manual (EU)* (archived in
//!    `trapexit/3do-docs`, `hardware/manuals/panasonic_fz-10_-_service_manual_eu.pdf`). Opened
//!    first-hand: §1-5 Block Explanation (p.9), `IC100` pin table (p.16), schematic p.24
//!    (`IC100 DA86C06020XV` and `IC120 ANVIL` pin wiring).
//! 8. Opera libretro, `https://github.com/libretro/opera-libretro` at pinned commit
//!    `ad9d717a44076282f059830ddf52f716bbd844d2`: `libopera/opera_arm.c` (lines 55–118,
//!    695–755, 829–852, 875–1070, 1278–1344, 1560–1647, 1671–1955, 2000–2225),
//!    `libopera/opera_arm.h`, `libopera/opera_clock.c` (lines 10–25).
//! 9. MAME, `https://github.com/mamedev/mame` at pinned commit
//!    `043dda967f580d5d926124c2f866b9e5ce46f663`: `src/mame/misc/3do.cpp` (lines 126–168,
//!    478–501, 566–605), `src/mame/misc/3do_madam.cpp` (lines 175–185).
//! 10. MAME, same commit `043dda967f580d5d926124c2f866b9e5ce46f663`: `src/devices/cpu/arm7/`
//!     `arm7.cpp` (lines 77–78, 556–615, 2773–2903), `arm7core.hxx` (lines 94–202),
//!     `arm7ops.cpp` (lines 596–650, 946–1046, 1254–1345, 1449–1620, 2174–2255).
//! 11. `SingleStepTests`, *arm7tdmi*, `https://github.com/SingleStepTests/arm7tdmi` at
//!     `e3097d88d428752736b949d94c094d5da50f0db6`, directory `v1` (45 `.json.bin` files pinned
//!     by SHA-256 in `crates/top-arm/tests/vectors.sha256`).
//! 12. ARM Limited, *ARM Architecture Reference Manual*, ARM DDI 0100E, June 2000 (archived at
//!     `https://datasheets.chipdb.org/ARM/arm.pdf`). Opened first-hand: §A8.5 Backwards
//!     compatibility from 32-bit architectures (pp.A8-9 to A8-10).

#[rustfmt::skip]
mod bus;
pub mod core;
pub mod decode;
mod direct;
mod disasm;
mod execute;
mod revision;
#[cfg(test)]
mod tests;

pub use bus::*;
pub use core::*;
pub use decode::{Armv3Class, booth_multiply_cycles, class_of};
pub use direct::DirectBus;
pub use disasm::{Arm7Instruction, ArmInstruction};

/// Revisions for the CPU and its hand-written continuation classes.
pub const CONTINUATION_REVISIONS: [u16; 5] = [
    revision::BEHAVIOUR_REV,
    revision::BUS_REV,
    revision::CORE_REV,
    revision::DECODE_REV,
    revision::EXECUTE_REV,
];
