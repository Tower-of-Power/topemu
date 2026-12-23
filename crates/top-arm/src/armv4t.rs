// SPDX-License-Identifier: MPL-2.0
//! ARM7TDMI(-S), `ARMv4T` — ARM and Thumb instruction sets, cycle timing and the bus-cycle
//! contract. Shared specification (Atari 2600 Harmony/Melody now, Game Boy Advance next).
//!
//! # Used in
//!
//! - NXP LPC2103 (ARM7TDMI-S) on the Atari 2600 Harmony and Melody cartridges \[7]\[8]\[9].
//!   The cartridge programs run in Thumb state; the resident bus-polling driver is ARM
//!   state code (see [`crate::harmony`]).
//! - Game Boy Advance (ARM7TDMI): the architectural parts of this header apply unchanged.
//!   Its wait states, prefetch buffer, DMA and open bus belong to M-GBA's S-GBA-CPU #464
//!   and S-GBA-BUS #465, which append sections here or in sibling modules.
//! - Not covered: `ARMv3` (3DO ARM60, SNES ST018: a sibling module of #436), `ARMv5`+ and
//!   Thumb-2 (Cortex-M ELF cartridges).
//!
//! Sources and levels. `official` below means "stated in the ARM manuals \[1]\[2]\[3]".
//! Those manuals were **not opened in this session**: such statements are recalled from the
//! manuals, cross-checked against the cycle sequences the reference emulators implement
//! \[5]\[7], and listed for a first-hand check in U-1460.
//!
//! # Overview
//!
//! A 32-bit little-endian RISC core with a three-stage pipeline (fetch, decode, execute)
//! and a single bus for instructions and data. Two instruction sets share the register
//! file: ARM state (32-bit instructions) and Thumb state (16-bit instructions, 19
//! formats). `BX` switches state. There is no MMU, no cache in the core, no interrupt
//! controller; the `SoC` supplies them \[1]\[2] (official).
//!
//! Registers (37 physical, 16 visible):
//!
//! ```text
//! R0-R7    shared by all modes
//! R8-R12   shared except FIQ (R8_fiq-R12_fiq)
//! R13 SP   banked per mode: USR/SYS share one; FIQ, IRQ, SVC, ABT, UND each have their own
//! R14 LR   banked the same way
//! R15 PC   one
//! CPSR     N31 Z30 C29 V28 | reserved 27:8 | I7 F6 T5 | M4:0
//! SPSR     one per exception mode (FIQ, IRQ, SVC, ABT, UND); none in USR/SYS
//! Mode M4:0  USR 10000  FIQ 10001  IRQ 10010  SVC 10011  ABT 10111  UND 11011  SYS 11111
//! ```
//!
//! Thumb state sees R0-R7 freely, SP/LR/PC through dedicated forms, and R8-R12 only through
//! the high-register forms (format 5). Reset enters SVC mode, ARM state, I and F set, and
//! fetches from address 0 \[1] (official). All other registers are undefined at reset; a
//! board that skips the reset sequence defines them itself (note 17).
//!
//! # Instruction classes
//!
//! ARM state, `cond` in bits 31:28 (`1111` never executes on `ARMv4T`):
//!
//! ```text
//! 000  data processing (register, shift by immediate or register); multiply (bits 7:4 =
//!      1001); swap (SWP/SWPB); halfword and signed loads/stores (bits 7:4 = 1SH1);
//!      BX (0001 0010 1111 1111 1111 0001 Rn); MRS/MSR register forms
//! 001  data processing with rotated 8-bit immediate; MSR immediate
//! 010  LDR/STR/LDRB/STRB, immediate offset         011  same, register offset (bit 4 = 0)
//! 100  LDM/STM                                     101  B/BL (24-bit signed word offset)
//! 110  LDC/STC (no coprocessor present)            1110 CDP, MCR, MRC (no coprocessor)
//! 1111 SWI
//! ```
//!
//! Thumb state, nineteen formats (the leading bits select; `.` is a detail bit):
//!
//! ```text
//!  1 000 op     move shifted register (LSL, LSR, ASR by 5-bit immediate)
//!  2 00011      add/subtract (register or 3-bit immediate)
//!  3 001 op     move/compare/add/subtract 8-bit immediate
//!  4 010000     ALU: AND EOR LSL LSR ASR ADC SBC ROR TST NEG CMP CMN ORR MUL BIC MVN
//!  5 010001     high-register ADD/CMP/MOV and BX
//!  6 01001      PC-relative load (word)
//!  7 0101 .. 0  load/store with register offset (word, byte)
//!  8 0101 .. 1  load/store sign-extended byte and halfword (STRH, LDRH, LDSB, LDSH)
//!  9 011        load/store with immediate offset (word, byte)
//! 10 1000       load/store halfword, immediate offset
//! 11 1001       SP-relative load/store
//! 12 1010       load address (ADD Rd, PC|SP, #imm8<<2)
//! 13 10110000   add offset to SP
//! 14 1011 .10.  PUSH/POP, optional LR/PC
//! 15 1100       multiple load/store (LDMIA/STMIA with write-back)
//! 16 1101       conditional branch (condition 1110 always taken (note 18), 1111 is SWI)
//! 17 11011111   SWI
//! 18 11100      unconditional branch (11-bit signed halfword offset)
//! 19 1111 H     long branch with link (two halfwords)
//! ```
//!
//! Class boundaries are official \[1]\[2]\[3]. Both reference emulators decode exactly these
//! Thumb formats and nothing of ARM state \[4]\[5] (see note 3).
//!
//! # Cycle timing
//!
//! Every instruction is a fixed sequence of bus cycles: **S** sequential (address follows the
//! previous cycle), **N** non-sequential, **I** internal (no transfer), **C** coprocessor.
//! The pipeline's instruction fetches are counted in these totals \[1]\[3] (official). The
//! count of an instruction is independent of the memory; the memory then stretches each
//! cycle (see [`crate::lpc2103`]).
//!
//! ```text
//! ARM instruction                        cycles
//! data processing                        1S            +1I if the shift amount is in a register
//!                                        +1S+1N if Rd = PC (pipeline refill)
//! MRS, MSR                               1S
//! LDR, LDRB, LDRH, LDRSB, LDRSH          1S+1N+1I      +1S+1N if Rd = PC
//! STR, STRB, STRH                        2N
//! LDM (n registers)                      nS+1N+1I      +1S+1N if PC in list
//! STM (n registers)                      (n-1)S+2N
//! SWP, SWPB                              1S+2N+1I      bus locked for the pair
//! B, BL, BX                              2S+1N         order S N S: wasted fetch, target, next
//! SWI, undefined, exception entry        2S+1N
//! MUL                                    1S+mI
//! MLA                                    1S+(m+1)I
//! UMULL, SMULL                           1S+(m+1)I
//! UMLAL, SMLAL                           1S+(m+2)I
//! CDP / LDC,STC / MCR / MRC              no coprocessor on the LPC2103: undefined instruction
//!
//! Thumb format                           cycles
//! 1, 2, 3, 12, 13                        1S
//! 4 shifts by register (LSL LSR ASR ROR) 1S+1I
//! 4 other ALU                            1S
//! 4 MUL                                  1S+mI
//! 5 ADD/CMP/MOV (Rd != PC), CMP          1S
//! 5 ADD/MOV with Rd = PC, and BX         2S+1N
//! 6, 7, 8, 9, 10, 11 loads               1S+1N+1I
//! 7, 8, 9, 10, 11 stores                 2N
//! 14 PUSH (n registers incl. LR)         (n-1)S+2N
//! 14 POP (n registers)                   nS+1N+1I       POP with PC: (n+1)S+2N+1I
//! 15 STMIA                               (n-1)S+2N
//! 15 LDMIA                               nS+1N+1I
//! 16 conditional branch                  taken 2S+1N, not taken 1S (cond 1110 always taken)
//! 17 SWI, 18 branch                      2S+1N
//! 19 BL (both halves together)           3S+1N          first half 1S, second half 2S+1N
//!
//! m (multiply early termination), from the multiplier operand Rs:
//!   m = 1 if bits 31:8 are all 0 or all 1      m = 2 if bits 31:16 are all 0 or all 1
//!   m = 3 if bits 31:24 are all 0 or all 1     m = 4 otherwise
//!   (unsigned long multiplies test only for all 0)
//! ```
//!
//! Counts are official \[1]\[3]. The reference emulators' Thumb sequences agree with every
//! Thumb row: loads N then I, stores N and an N next fetch, push/pop S/N mixes, shifts +1I,
//! branch refill N then S \[4]\[5] (consensus; Gopher2600 `cycles.go`,
//! `thumb.go:213-221,774-800,1054,1119,1569-1601,1661-1686`; Stella
//! `Thumbulator.cxx:1923-1958,2281-2312,2350-2480`).
//!
//! # Bus-cycle contract (what the CPU drives)
//!
//! Each bus cycle presents: kind (N, S, I), 32-bit address, size (byte, halfword, word),
//! direction, and whether it is an instruction fetch or a data access (the `nOPC`/`PROT0`
//! distinction) \[1] (official). SWP asserts a lock across its read and write.
//!
//! - **S** continues a burst: same memory block as the previous cycle, address advanced by
//!   the access size. The first fetch after any PC change is **N**.
//! - **I** cycles do not transfer data, but the CPU broadcasts the address of the next
//!   cycle during them. In a **merged I-S** cycle the next cycle is sequential to a
//!   location already addressed, so the memory system gets the decode time and the I-S pair
//!   costs one cycle less \[1] (official, TRM section 3, as quoted in Gopher2600
//!   `cycles_arm7tdmi.go:25-42`).
//! - **Back-to-back N** cycles occur on STR (data write, then the next fetch). A memory
//!   that cannot answer an immediate second N must stretch the cycle; the CPU itself adds
//!   nothing \[1] (official). Gopher2600 charges an invented factor for this \[5]; ours
//!   does not (note 6).
//! - Stretching is done by the memory system through the clock-enable/wait input: a cycle
//!   lasts as many core clocks as the addressed memory needs \[1] (official).
//! - A shared cycle trace is the artefact the C-BUS0 extension (#480) and the per-cycle
//!   gates need: `(kind, address, size, read|write, fetch|data, lock)` per cycle, in
//!   program order, before any stretching. The core hands the bus the address exactly as the
//!   CPU computes it (low bits included, as on the pins); the bus rounds it down to the transfer
//!   size and the core rotates or sign-extends the data itself (note 7).
//!
//! # Behaviour and quirks
//!
//! 1. **PC as seen by instructions.** ARM state reads R15 as the instruction address plus
//!    8, Thumb state plus 4 (two instructions ahead). In ARM data processing with a
//!    register-specified shift, R15 reads plus 12. A store of R15 (STR, STM) writes the
//!    instruction address plus 12 in ARM state \[1]\[3] (official, `ARMv4T` documents the
//!    +12 as implementation behaviour). Thumb `ADD Rd, PC` and `LDR Rd, [PC, #n]` use the
//!    word-aligned `PC+4` \[3] (official). Both emulators keep the same convention: they
//!    advance PC by two before execution and add two more for the pipeline \[4]\[5]
//!    (consensus, Stella `Thumbulator.cxx:1135-1160`, Gopher2600 `arm.go:848-905`).
//! 2. **Pipeline refill.** Any write to PC (B, BL, BX, data processing or load into PC,
//!    POP {PC}, LDM with PC) discards the two prefetched words and costs one N fetch at the
//!    target and one S fetch after it \[1]\[3] (official). Both references charge exactly
//!    N then S \[4]\[5] (consensus, Stella `Thumbulator.cxx:789-808`, Gopher2600
//!    `cycles.go:126-130`).
//! 3. **What the references actually execute.** Both emulate **Thumb state only**.
//!    A `BX` to an even target (ARM state) ends the run of custom code and returns
//!    control to the cartridge model; neither runs ARM-state code \[4]\[5] (consensus,
//!    Stella `Thumbulator.cxx:1581-1827`, Gopher2600 `arm.go`, package comment
//!    `doc.go:15-32`). The resident driver is therefore modelled natively, not executed
//!    (see [`crate::harmony`], U-1461). A complete ARM state is still specified here
//!    because hardware runs it and because M-GBA needs it.
//! 4. **Shifter.** Shift by immediate: `LSL #0` leaves the value and C unchanged; `LSR #0`
//!    and `ASR #0` encode a shift of 32 (C = bit 31, result 0 or sign fill); `ROR #0`
//!    encodes RRX (rotate right one through C). Shift by register uses the low byte: 0
//!    leaves value and C, 32 gives C = bit 0 (LSL) or bit 31 (LSR), more than 32 gives 0
//!    with C = 0 (ASR replicates the sign; ROR takes the amount modulo 32 and, at exactly a
//!    multiple of 32, C = bit 31) \[2] (official). Thumb shifts follow the same rules.
//! 5. **Multiply.** MUL/MLA set N and Z from the result; C is meaningless and V is
//!    unchanged on `ARMv4T` \[2] (official). The early-termination operand is Rs. For
//!    Thumb `MUL Rd, Rm`, which is `MULS Rd, Rm, Rd`, a strict reading makes Rs the
//!    **old Rd**; both references instead test the source register Rm \[4]\[5]
//!    (consensus, Stella `Thumbulator.cxx:2281-2312`, Gopher2600 `thumb.go:728-800`).
//!    This is only a cycle-count difference (U-1460); the core follows the references. The
//!    value left in C after any multiply is not defined by the architecture; the public
//!    vectors \[10] hold an operand-dependent value that is not reproduced: the core clears C
//!    (U-1463).
//! 6. **Unmodelled memory stretch penalty.** Gopher2600 multiplies back-to-back N cost by
//!    1.3 for flash and 1.8 for RAM, and calls the values "best guess and observation"
//!    \[5] (single-source, `cycles_arm7tdmi.go:84-100`). The contract uses whole core
//!    clocks only (no floating point in `top-core`), so this term is not adopted; see
//!    [`crate::lpc2103`] note 6.
//! 7. **Loads.** LDR from a non-word-aligned address rotates the aligned word right by
//!    8 x (address mod 4) \[2] (official). LDRB zero-extends. LDRH/LDRSH/LDRSB with a
//!    misaligned halfword address are architecturally unpredictable on `ARMv4T` and differ
//!    by implementation (U-1462). Stores drop the low address bits for the bus. Both
//!    references refuse a misaligned halfword or word access, but differently: Stella raises
//!    a fatal error that stops the program, while Gopher2600 records a memory fault that its
//!    default setting logs and then ignores, so execution continues \[4]\[5]
//!    (single-source each, Stella `Thumbulator.cxx:375-381,618-623`, Gopher2600
//!    `memory_access.go:156-158,284-286`, `arm.go:1042-1048`, `architecture.go:148`).
//!    Compiled cartridge code never emits them. The core, following the public vectors \[10]
//!    (single-source), reads the aligned halfword and then rotates a misaligned `LDRH` right by
//!    8 bits (the odd byte lands in bits 7:0), and turns a misaligned `LDRSH` into a signed
//!    byte load of the odd byte. Both put the unaligned address on the bus (U-1462).
//! 8. **Block transfers.** Registers move lowest-numbered at the lowest address in all four
//!    addressing modes (IA, IB, DA, DB). Write-back is the final address. With the base
//!    register in the list: LDM keeps the loaded value; STM stores the **old** base if
//!    the base is the first register in the list and the **new** base otherwise \[2]
//!    (official). An empty list is unpredictable on `ARMv4T`, and a Thumb empty list is
//!    undefined as well (U-1460). `LDM` with S and no PC reads the user bank; with PC it
//!    copies SPSR to CPSR \[2] (official).
//! 9. **SWP** is read-then-write with the bus locked; a byte form exists. Misaligned word
//!    SWP rotates like LDR \[2] (official).
//! 10. **BX** copies bit 0 of the register into T and clears it from PC. Thumb `BX`
//!     accepts R0-R14 and PC (PC reads plus 4) \[2]\[3] (official). The references treat
//!     an odd target as "stay in Thumb" and an even target as an exit (note 3). The core
//!     executes both states: an even target enters ARM state with bit 0 cleared (bit 1 is
//!     kept, note 18).
//! 11. **Thumb long branch with link.** The first halfword (H=10) sets LR to
//!     `PC+4 + (signed offset high 11 bits << 12)`. The second (H=11) jumps to
//!     `LR + (offset low 11 bits << 1)` and sets LR to the address after the pair, bit 0
//!     set \[3] (official). The pair is two ordinary instructions, so an interrupt may fall
//!     between them. Both references execute it that way \[4]\[5] (consensus).
//! 12. **Undefined instructions and coprocessors.** An undefined opcode, or any coprocessor
//!     instruction with no coprocessor attached, takes the undefined-instruction exception
//!     \[1]\[2] (official). The LPC2103 has no coprocessor. The references never take it:
//!     Stella ends the run with an "invalid instruction" message, and Gopher2600 panics
//!     inside its step function (an unimplemented SWI included) and converts the panic into
//!     an execution-error yield \[4]\[5] (single-source each, Stella
//!     `Thumbulator.cxx:2873-2881`, Gopher2600 `arm.go:848-856`, `thumb.go:1841`; U-1462).
//!     The core implements the architecture: every undefined opcode and every coprocessor
//!     instruction takes the undefined-instruction exception (vector 0x04, return address the
//!     next instruction, mode UND, 2S+1N). The Thumb conditional branch with condition 1110
//!     is not undefined here: the public vectors \[10] execute it as an always-true branch
//!     (single-source, U-1466).
//! 13. **Exceptions.** Vectors at 0x00 reset, 0x04 undefined, 0x08 SWI, 0x0C prefetch abort,
//!     0x10 data abort, 0x14 reserved, 0x18 IRQ, 0x1C FIQ. Priority, highest first:
//!     reset, data abort, FIQ, IRQ, prefetch abort, then SWI and undefined (mutually
//!     exclusive) \[1]\[2] (official). Entry: `SPSR_mode` := CPSR; mode := the exception's;
//!     T := 0 (always ARM state); I := 1 (and F := 1 for reset and FIQ); `LR_mode` := the
//!     return address; PC := vector. Saved return address and the instruction that returns:
//!     SWI and undefined: the next instruction (`MOVS PC, LR`); IRQ and FIQ: the next
//!     instruction to execute plus 4 (`SUBS PC, LR, #4`); prefetch abort: the aborted
//!     instruction plus 4 (`SUBS PC, LR, #4`); data abort: the aborted instruction plus 8
//!     (`SUBS PC, LR, #8`). In Thumb state the saved value is computed for the Thumb
//!     instruction size so that the same return forms work. Entry costs 2S+1N. IRQ and
//!     FIQ are sampled at instruction boundaries, so latency adds the remainder of the
//!     current instruction (a long LDM is the worst case) \[1] (official). No reference
//!     models any exception; custom cartridge code in the references never takes one
//!     (U-1461, U-1483).
//! 14. **Endianness.** Little-endian on the LPC2103. The `ARMv4T` core also has a
//!     big-endian mode selected by a pin; the 3DO ARM60 variant (#436) uses it.
//!     Bytes within a word are not interchangeable, so the bus cycle contract carries the
//!     transfer size and lets the board place byte lanes (C-BUS0, #480).
//! 15. **Condition codes** EQ NE CS CC MI PL VS VC HI LS GE LT GT LE AL, defined on N Z C V
//!     as usual; `NV` (1111) is reserved on `ARMv4T` and the instruction does not execute
//!     \[2] (official).
//! 16. **MSR/MRS.** In USR mode only the flag bits of CPSR are writable. The T bit cannot
//!     be changed by MSR on `ARMv4T`; state changes only through BX, exceptions and return
//!     forms \[2] (official). Divergence: the public vectors \[10] let a privileged-mode MSR
//!     write T (state flips, the pipeline is not flushed); the core does the same (single-source,
//!     note 18).
//! 17. **Board-defined start.** The reference emulators do not run reset. They start custom
//!     code in Thumb state at an address chosen by the driver layout with a stack pointer
//!     and link register supplied by the cartridge model (see [`crate::drivers`] for
//!     the four layouts) \[4]\[5]. Registers other than SP, LR and PC are zero in Stella
//!     (`Thumbulator.cxx:2884-2891`).
//!
//! 18. **Behaviour settled by the public vectors \[10]** (U-1464; single-source, generated from
//!     `NanoBoyAdvance`, which the GBA contract adopts; each fixes a case the architecture leaves
//!     unpredictable or does not state; the core reproduces them and the vector test checks them):
//!     - A branch target keeps all its bits in ARM state (R15 = target + 8 even when bit 1 or
//!       bit 0 is set); the bus drops the low bits of the fetch address. Thumb state drops
//!       bit 0. `BX` clears bit 0 in both states.
//!     - A write to R15 other than a branch (`MRS PC`, no refill) leaves the written value plus 4.
//!       A base write-back into R15 (single, halfword or block transfer) flushes the pipeline;
//!       single and halfword transfers refill from the written value plus 4, block transfers from
//!       the written value. A load of the base register wins over its write-back.
//!     - Data processing with S and Rd = R15 copies SPSR to CPSR when the mode has an SPSR
//!       (compare opcodes included); in user and system mode it sets N, Z, C, V normally.
//!     - A multiply reads R15 one word further on (the internal cycles come first); `SWP` reads
//!       its Rn and Rm the same way. A multiply or `SWP` with Rd = R15 refills the pipeline; with
//!       `RdHi` = `RdLo` the high word wins.
//!     - `STM`/`LDM` with S and no PC use the user bank and write the base back to the user
//!       bank. An `STM` that lists the base after its first register stores the written-back base,
//!       R15 included. A Thumb or ARM `STM` of R15 stores the instruction address plus 12 (ARM) or
//!       plus 6 (Thumb, only reachable through an empty list).
//!     - An empty register list transfers R15 alone and moves the base by 0x40.
//!     - Writing a CPSR mode pattern that names no mode keeps the previous register bank and sets
//!       the mode bits as written with bit 4 forced to 1; MSR may also set T.
//!     - Thumb `POP {}` and `LDMIA` with an empty list keep bit 0 of the loaded PC; the core
//!       drops it (U-1465, the vector test skips these cases).
//!     - The first fetch of an instruction carries the sequential flag the bus history gives
//!       it; the core says N or S by the cycle table. `SWP` locks both halves here, the vectors
//!       lock only the write (U-1467).
//!
//! # Conformance material
//!
//! - The `SingleStepTests` ARM7TDMI vector set \[10] (45 files x 50 000 cases: every ARM class and
//!   every Thumb format, including coprocessor and undefined encodings) is the independent
//!   oracle for registers, banks, CPSR/SPSR, the two prefetched opcodes and the ordered list
//!   of bus transactions with their widths and data. It carries no cycle counts and no
//!   internal cycles, so the cycle table above is checked by the unit tests of this crate
//!   instead. The files are media and stay out of the repository; `tests/vectors.sha256` pins
//!   them. Fetch them into a scratch directory, run `sha256sum -c`, and run
//!   `TOP_ARM_VECTORS=<dir> cargo test -p top-arm --test vectors -- --ignored`
//!   (`TOP_ARM_VECTOR_LIMIT` caps the cases per file, 0 means all). All 2 250 000 cases pass
//!   except two documented exclusions: the C flag after a multiply (U-1463) and Thumb
//!   empty-list loads of PC (U-1465).
//! - Cartridge code in these emulators is compiled C. The mix that matters is Thumb
//!   data processing, shifts, MUL, load/store word and byte, PUSH/POP, LDMIA/STMIA, BL,
//!   conditional branches and BX.
//! - Timing of flash and the MAM is checked by the unit tests of [`crate::lpc2103`].
//!
//! # Implementation
//!
//! [`crate::Cpu`] runs one instruction per [`crate::Cpu::step`]; a stop point is an
//! instruction boundary, and the whole state is the plain [`crate::State`] (registers with
//! banking, CPSR, SPSR, the two prefetched opcodes, the live bank slot), a `Pod`, so a save at a
//! boundary restores into a fresh core (ADR-0003/0013 form at instruction granularity; a
//! micro-op form with mid-instruction stops, as the 68000 has, can replace `step` without
//! changing the bus trait). The core is monomorphized per [`crate::Bus`]. Decode is
//! table-generated (a 4096-entry class table keyed by opcode bits 27:20 and 7:4 for ARM, a
//! `match` on the top five bits for Thumb); there is no JIT, no floating point and no
//! `unsafe`. Every cycle is a [`crate::Cycle`] call carrying kind, the exact address, size,
//! direction, fetch and lock, so a board adds wait states and the per-cycle trace of the
//! bus-cycle contract is the stream of calls. IRQ and FIQ are level inputs sampled at the
//! start of `step` (FIQ first, masked by CPSR F and I). GBA wait states, prefetch buffer, DMA
//! and open bus are the board's `Bus` (M-GBA #464/#465, #480); the 3DO ARM60 is a sibling
//! variant (#436).
//!
//! # Known unknowns
//!
//! - U-1460: first-hand check of the cycle and ISA statements above against the ARM
//!   manuals, the multiplier operand for Thumb MUL, and empty-list block transfers.
//! - U-1461: entry and exit of cartridge code through BX to ARM state, and the driver's
//!   exception use.
//! - U-1462: misaligned halfword loads, undefined instructions and out-of-range accesses on
//!   the real cartridge chip.
//! - U-1463: the C flag left by MUL, MLA and the long multiplies.
//! - U-1464: the unpredictable corners of note 18 (R15 as base or destination outside branches,
//!   S-bit user-bank write-back, invalid mode patterns) which the vectors fix and hardware may not.
//! - U-1465: Thumb `POP {}` and `LDMIA` with an empty list (bit 0 of the loaded PC).
//! - U-1466: Thumb conditional branch with condition 1110 (architecturally undefined; the
//!   vectors branch).
//! - U-1467: whether `SWP` asserts the bus lock during its read, as this core does, or only
//!   during its write, as the vectors record.
//! - U-1469: availability and coverage of the ARM7TDMI instruction vectors (answered for the
//!   architectural state by \[10]; cycle counts remain unanswered).
//!
//! # References
//!
//! 1. ARM, *ARM7TDMI-S Technical Reference Manual*, r4p3, DDI 0234B, chapters on programmer's
//!    model, memory interface and instruction cycle timings. Section numbers are those quoted
//!    in Gopher2600 comments (3.3.1 nonsequential cycles, page 3-8 merged I-S, 7.2 cycle
//!    count summary, 7.6 and 7.7 data operations). Not opened this session.
//! 2. ARM, *ARM Architecture Reference Manual*, DDI 0100, `ARMv4T` sections (conditions,
//!    shifter, multiply, load/store, block transfer, exceptions, PSR). Not opened this
//!    session.
//! 3. ARM, *ARM7TDMI Data Sheet*, DDI 0029G, instruction cycle timings and Thumb formats.
//!    Not opened this session.
//! 4. Stella `d3b63f664e7a9ea77f19bd7d568ac2fef88d0137`, `src/emucore/Thumbulator.cxx` and
//!    `Thumbulator.hxx`.
//! 5. Gopher2600 `ad4c8d52bc797dff10d2a2c8e95a0de679235fa2`,
//!    `hardware/memory/cartridge/arm/` (`arm.go`, `cycles.go`, `cycles_arm7tdmi.go`,
//!    `thumb.go`, `memory_access.go`).
//! 6. MAME `c94e98df8fa5e863db1cd7eca379200a96936d6a`, `src/devices/cpu/arm7/` (a full ARM7
//!    core with a coarse timing model). Not used for cycle counts here.
//! 7. Same Stella and Gopher2600 revisions as above for the cycle sequences.
//! 8. NXP, *LPC2103 errata sheet*, rev. 2, 1 March 2011 (opened; see [`crate::lpc2103`]).
//! 9. NXP, *UM10161 LPC2101/02/03 user manual*. Not opened (the copy fetched was truncated).
//! 10. `SingleStepTests`, *arm7tdmi*, `https://github.com/SingleStepTests/arm7tdmi` at
//!     `e3097d88d428752736b949d94c094d5da50f0db6`, directory `v1` (binary `.json.bin` files,
//!     generated from `NanoBoyAdvance`). SHA-256 of each file in `tests/vectors.sha256`.
//!
//! # Game Boy Advance (S-GBA-CPU, #464)
//!
//! The AGB runs a little-endian ARM7TDMI at 16,777,216 Hz, with ARM and Thumb on
//! the same fetch/decode/execute pipeline and the same CPU bus. The ARM classes
//! and 19 Thumb formats above apply, with the decode exceptions in GBA-6 below.
//! The CPU register map above applies in full. R0–R7 and PC are shared, FIQ
//! banks R8–R14, IRQ/SVC/ABT/UND bank R13–R14, and USR/SYS share all their
//! registers. Each of the five exception modes owns an SPSR. In USR/SYS, MRS
//! of SPSR reads CPSR and MSR to SPSR has no effect in the pinned model. Reset starts in ARM at
//! vector 0 with SVC selected and I/F set. The GBA board owns IE, IF, IME,
//! WAITCNT, HALT/STOP, Game Pak prefetch, DMA, BIOS protection and open bus
//! (#465 and #474). A retail GBA supplies IRQ and leaves FIQ inactive. ABT
//! and FIQ banks remain software-accessible. An unmapped GBA memory read has
//! a board-defined open-bus result, so it does not enter ABT. \[G1]\[G2]\[G3]
//! (official for the architectural map and reset; single-source GBATEK for
//! the retail FIQ connection; consensus for the GBA register and bus model).
//! Begin the cycle trace at reset release with the N/S refill at 0/4 in
//! the `NanoBoyAdvance` model. Mesen2 charges two initial I clocks first
//! \[G2\]. U-2606 tracks the offset between silicon reset release, board
//! clock zero and the first BIOS fetch.
//!
//! ## Numbered GBA behaviours
//!
//! **GBA-1. Fetch history, pipeline, and PC.** \[G1]\[G2]\[G3]\[G8] (consensus for
//! the scheduled transfers; official for architectural PC and nominal counts).
//! For a live instruction at A, its leading bus operation fetches A+8 (ARM
//! word) or A+4 (Thumb halfword), using the N/S class left by the preceding
//! instruction. Execute the previously latched opcode. A taken PC change
//! discards the queued opcodes, including the leading fetch, which still
//! occurs and can affect timing and bus latches. Fetch the destination as N
//! and its successor as S, using the destination state's width. The next
//! leading fetch after refill is S. Clearing the pipeline neither rewinds nor
//! replaces a completed bus access.
//!
//! The architectural PC reads as A+8/A+4; ARM register-specified shifts read
//! the shift amount before the extra cycle (PC=A+8 for Rs), but use A+12 for
//! PC as Rn or Rm. ARM stores of PC use A+12. Thumb literal loads and
//! PC-relative address generation use (A+4) rounded down to a word boundary.
//! BX selects T from target bit 0 and keeps bit 1 in an ARM target in the
//! `NanoBoyAdvance` model. Instruction memory uses width-aligned fetches even
//! when the internal PC has low bits. Ordinary Thumb branches and POP with
//! explicit PC clear bit 0; empty-list Thumb loads have a separate rule.
//! The two Thumb BL halves retire independently and can have IRQ entry
//! between them. Privileged MSR writing T changes the decode state without
//! refilling under the pinned model. \[G1]\[G2] (single-source for raw PC and
//! MSR-to-T details; U-2603).
//!
//! **GBA-2. Ordered cycles.** \[G1]\[G2]\[G3]\[G8] (consensus for normal access
//! order; single-source for the empty Thumb load schedule). F is the leading
//! fetch with inherited N/S. N/S in the middle column are data accesses
//! except for the explicitly labelled refill. I is a nominal internal core
//! clock with no read or write. The right column is the class for the *next*
//! leading fetch. This ordering supplements the incremental counts above,
//! which can attribute a trailing fetch cost to the instruction that caused
//! it. In particular the 2N store count does not mean the leading fetch of
//! every store is N.
//!
//! ```text
//! Class (ARM and Thumb unless specified)          In order after F               Next F
//! ALU, immediate shift, PSR, address, SP adjust  none                           S
//! Failed condition (ARM incl. NV, Thumb branch)  none                           S
//! Register shift (ARM DP or Thumb ALU)            I                              N
//! Multiply / accumulate                         I repeated (GBA-3)            N
//! Single load                                    N read, I                      N
//! Single store                                   N write                        N
//! LDM / POP, n transfers                         N read, (n-1) S reads, I      N
//! STM / PUSH, n transfers                        N write, (n-1) S writes        N
//! SWP / SWPB                                     N read, N write, I             N
//! B / BL / BX, or SWI / ARM UND / IRQ             N fetch, S fetch (refill)      S
//! Thumb BL first half                            none                           S
//! Other PC writes that branch                    normal body then N,S refill   S
//! Thumb empty POP / LDMIA                        N word read, N,S refill        S
//! ```
//!
//! Every fetch is read-only and carries its address, fetch role and width.
//! LD/ST supply effective address (including low bits), byte/halfword/word
//! width, direction, privilege, and store payload when applicable. Block
//! beats are words and go in ascending address order. ARM T-form single
//! transfers use unprivileged data access even in privileged modes; fetch
//! privilege stays tied to the CPU mode \[G8] (official). I has no memory or
//! lane side effect and presents the next address for trace purposes
//! (U-2605). A branch target starts a new stream. The board may split one
//! CPU request into physical beats, stretch it, apply an N penalty, or
//! satisfy a Game Pak fetch from its prefetch buffer. GBATEK describes the
//! N fetch cost after internal cycles with prefetch disabled; the core
//! preserves the class and the board implements WAITCNT and prefetch policy.
//!
//! **GBA-3. Multiply.** \[G1]\[G2]\[G4]\[G5]\[G8] (consensus for the GBA timing
//! operand, official for ARM iteration counts and N/Z/V, hardware-tested
//! model for C). ARM uses Rs, Thumb uses the *old destination*, with the
//! source as multiplicand. Use the first matching iteration count m from
//! the shared table (all-zero or all-one upper bits, and only all-zero for
//! unsigned long). After F, short MUL takes m I clocks, MLA and long
//! non-accumulate m+1, and long accumulate m+2. N/Z describe the entire
//! 32- or 64-bit result. V is preserved. ARM with S clear preserves all
//! flags. Thumb MUL and ARM with S set replace C with the output of the
//! multiplier's last carry-path shift. Compute it from the *original*
//! operands and accumulator, including short/long and signed/unsigned
//! selection, using the carry-save datapath described in \[G4]. It is not
//! the carry-out of adding the product to the accumulator. Equivalences
//! useful for gates: after four iterations in a short multiply, C is one
//! exactly when Rs[31:30] is binary 10; after early termination, C is the
//! top bit of the final low-word carry contribution (accumulator low word
//! participates). In the full-length long case it is bit 63 of the
//! normalized partial carry, affected by signedness and the accumulator
//! high word. For example, ARM MULS with Rm=1 and Rs=0x80000000 produces
//! 0x80000000, N=1, Z=0, C=1, and four I clocks, with V preserved. Treat
//! the public vectors above as `NanoBoyAdvance`-derived and add hardware
//! research or separately sourced expectations for carry coverage.
//!
//! **GBA-4. Misalignment and SWP.** \[G1]\[G2]\[G3]\[G7]\[G8] (consensus for
//! the values and aligned storage; single-source GBA model for the odd
//! LDRSH request width and unresolved pin-level cases). Round the physical
//! word address down and rotate a single word load or word SWP right by
//! 8*(address & 3). LDRH at an odd address rotates the zero-extended
//! aligned halfword right by 8 in 32 bits (0x1234 becomes 0x34000012).
//! Odd LDRSH makes an **8-bit read at the odd address** and sign-extends
//! that byte (0x80 becomes 0xFFFFFF80). Even LDRSH reads and sign-extends
//! a halfword. LDM/POP use aligned word data without rotation. STR/STRH
//! and the write of SWP use aligned physical lanes and unrotated payload.
//! Narrow writes are right-justified at the request seam; the ARM bus lane
//! helpers replicate them on the 32-bit bus. An individual GBA region may
//! impose further byte-lane rules under #465.
//!
//! SWP's data read and write are one atomic pair for the arbiter. The
//! hardware signal is documented over the pair [G8 §6.7]; `NanoBoyAdvance`
//! tags only the write to prevent DMA starting after the read, permitting
//! DMA before the first beat \[G1]. Represent the first beat as a lock
//! acquisition and the second as its release, including across a save or
//! debugger cut. The I clock after the pair is outside the lock. U-2602
//! tracks pin-level timing and the exact boundary on GBA silicon.
//!
//! **GBA-5. Register lists and bank effects.** \[G1]\[G2]\[G3]\[G6] (consensus
//! on normal results and one PC transfer for empty lists; single-source
//! for the empty Thumb timing and divergence defaults). IA starts at B,
//! IB at B+4, DA at B-4*n+4, DB at B-4*n. The old base B is used for
//! addressing, the span is 4*n, and enabled write-back is B +/- span.
//! With an empty list n=16 for addressing and write-back but the only bus
//! beat transfers PC. Thumb LDMIA/STMIA/POP add 0x40; empty PUSH subtracts
//! 0x40 and stores there. A Thumb PC store through an empty list writes
//! A+6. ARM LDM with write-back updates the base after the first beat and
//! before writing that beat's destination, so a loaded base wins. Thumb
//! LDMIA skips normal write-back if the base is listed, while ordinary
//! POP updates SP after its load I clock (before I if PC is loaded).
//! STM writes old base when it is first, then writes back before subsequent
//! beats, so a listed base later supplies the new value. PUSH sets SP to the
//! final base before its writes. An empty Thumb POP/LDMIA uses the raw
//! loaded PC for the refill, has no load I cycle, and writes back after
//! refill under `NanoBoyAdvance`. An ordinary explicit PC POP keeps its I
//! and clears bit 0. Mesen2 retains the load I clock and aligns the fetched
//! PC for the empty cases. U-2604 tracks timing and raw PC visibility.
//!
//! For STM with S, and LDM with S without PC, the privileged bank supplies
//! the starting address and the user bank supplies transfer registers and
//! receives enabled write-back under the pinned model. Thus a banked base
//! stored as the first register can be the old *user* register, distinct
//! from the address base. If LDM with S loads PC, use the active bank for
//! the transfer and restore CPSR from SPSR before fetching the target,
//! including its width. After privileged LDM of the user bank without PC,
//! `NanoBoyAdvance` models two clocks in which reads of R8–R14 OR the user
//! and current values and writes reach both banks. Mesen2 models a similar
//! conflict with a bus-cycle countdown. Use `NanoBoyAdvance` elapsed timing
//! pending U-2601. Architectural USR/SYS and ordinary banked accesses
//! follow the shared map.
//!
//! **GBA-6. Exceptions, PSR and reserved decode.** \[G1]\[G2]\[G3]\[G6]\[G8]
//! (official for architectural exception semantics; `NanoBoyAdvance` defaults
//! for disputed encodings and sampling). Keep separate the peripheral
//! source, the controller line and the CPU I-mask latch. In the pinned
//! scheduler an IRQ source or IE/IF/IME write schedules register commit
//! after one clock, then the CPU line transition after two more clocks from
//! commit if IME && (IE & IF != 0) changes. The HALT wake availability
//! path uses IE & IF with a one-clock delay from commit and ignores IME.
//! #465 owns those events, including source-specific timing. At instruction
//! start, decide IRQ using the line and saved I from the preceding
//! instruction start (before its fetch). Capture live I for the next
//! boundary. Refill instead refreshes the I latch from the resulting CPSR,
//! including after an exception return. Thus an MSR enabling IRQ with an
//! already asserted line can allow one more instruction, while a refill
//! establishes the new mask before the target instruction. No mid-instruction
//! vectoring during a wait, multiply or block transfer. At an eligible
//! boundary, the discarded fetch uses inherited N/S and old state width,
//! then IRQ entry saves live CPSR, banks LR to next-to-execute+4, selects
//! IRQ/ARM, masks I, and fetches word N at 0x18 and word S at 0x1C. There is
//! no separate acknowledge cycle or automatic IF clear. SUBS PC,LR,#4
//! restores CPSR and refills the return pipeline. Mesen2 separately tracks
//! line history at transfer and DMA edges, whereas ares moves the sampled
//! mask along its pipeline. Neither model warrants collapsing the CPU
//! mask latch and controller propagation into a single delay. SWI and trapping UND save
//! the next sequential instruction address, mask I, enter ARM SVC/UND at
//! 0x08/0x04, respectively, and can return with MOVS PC,LR. Priority and
//! abort return offsets for the shared CPU are in note 13. U-2600 covers
//! exact line-edge races with wait, DMA, and CPSR writes.
//!
//! Condition failure precedes ARM decode, including cond=0xF. With no
//! coprocessor the ARM coprocessor classes, and the defined ARM undefined
//! space such as register-offset single-transfer class with bit 4 set,
//! trap to UND. Thumb 0xDE00–0xDEFF branches as AL and 0xDF00–0xDFFF
//! is SWI. BX ignores bit 7 (0x4780–0x47FF): it branches normally and does
//! not write LR; mGBA alone treats that range as illegal. In other reserved Thumb classes the `NanoBoyAdvance` fallback
//! consumes the leading fetch and shifts the pipeline, without a trap,
//! further cycles, or PC increment. Keep this explicit as a provisional
//! reference behaviour: the ARM data sheet describes a Thumb UND trap
//! and Mesen2 has a distinct invalid-op path. Likewise the `ARMv5` doubleword
//! encodings in the signed-store slots are I-only in `NanoBoyAdvance`
//! (two I for the byte-signed slot, one for the halfword-signed slot,
//! with addressed base write-back between/post I); these touch no data
//! memory. The coarse decoder also recognizes aliases for BX, multiply,
//! SWP and PSR transfers that the current core sends to UND. Use the
//! pinned decode behaviour on those aliases and track silicon coverage
//! under U-2603. Invalid CPSR modes in that reference select a distinct
//! bank, clear R8–R14 and invalid SPSR on entry, and suppress subsequent
//! banked writes. Mode bit 4 is forced on control-field writes. This
//! replaces shared note 18's old-bank policy for the GBA profile only.
//!
//! **GBA-7. Unified bus and DMA.** \[G1]\[G2]\[G3] (consensus on arbitration
//! between accesses and overlap of internal clocks). A DMA request can win
//! between CPU cycles of one instruction, including adjacent LDM/STM beats
//! or the two fetches of a refill. A started beat completes under the
//! board's wait and arbitration rules; the CPU's next bus operation waits
//! for grant. CPU I clocks can advance during DMA occupancy. Their overlap
//! consumes one timeline interval and does not issue another memory beat.
//! Keep CPU-requested N/S distinct from the board's effective burst and
//! wait decision after ownership changes, Game Pak boundaries or prefetch
//! activity. Keep the CPU fetch context and DMA owner distinct for open
//! bus, debugging and trace attribution. #465 owns board rules and
//! arbitration edges, including how DMA changes effective burst timing.
//!
//! ## Implementation work order for #482
//!
//! 1. **`cpu.rs`: expose resumable execution.** Replace the synchronous GBA
//!    path through `Cpu::step`, `advance`, `refill`, `read`, `write` and
//!    `internal` with a bounded cycle state machine on the C-BUS0
//!    `top_bus::Master` contract (`now`, `run` with `Limit` and sampled
//!    inputs). Separate start, grant, finish and retire. A resumed wait
//!    must reuse the master/sequence identity and never repeat a bus
//!    effect or instruction retire event. Persist nominal I work, pending
//!    transaction and completion phase, opcode, execute/fetch addresses,
//!    both queued opcodes, next fetch class, decoded instruction
//!    continuation, partial destination and write-back, IRQ latch, bank
//!    conflict expiry and pending refill/exception. Validate each cut at
//!    post, grant, finish, I, within a block list and between refill
//!    fetches. Keep the existing Harmony/LPC2103 instruction entry usable
//!    and its behaviour selectable independently. Version new positional
//!    state identities and test resumed vs uninterrupted traces and state.
//!
//! 2. **`bus.rs` and C-BUS0 (#480).** Drive `top_bus::arm::arm_cycle_req`
//!    with absolute request edge, stable sequence/master, N/S and
//!    privilege via `ArmMeta`, and `CycleKind::Fetch/Read/Write`. Sizes
//!    `Byte/Half/Word` map to `top_bus::Size::Byte/Word/Long`, respectively.
//!    Pass the raw computed data address and low-width write payload.
//!    Align and select read lanes once at the board boundary using the
//!    ARM helpers, then rotate/sign-extend in the core. Map the SWP pair
//!    to `RmwRead/RmwWrite` and preserve lock ownership through suspension.
//!    Use `ArmInternalWork` / `Bus::charge` for one I clock at a time,
//!    with next address and privilege available for tracing. Use
//!    `Access::{Done,Granted,Posted}` and `Finish::{Done,Pending}` with
//!    `Bus::until` and both `Limit` bounds. No fake memory request for I or
//!    IRQ. Expose side-effect-free CPU/pipeline snapshots and logical CPU
//!    bus observations. Board DMA traffic has a separate master ID.
//!
//! 3. **`cpu.rs`: fix fetch and IRQ ordering.** `step` currently checks
//!    live I and `enter` always wastes an S fetch. Save I at the start,
//!    use the preceding sample for the decision, and reset it at completed
//!    refill (GBA-6). Move the leading fetch before instruction-specific
//!    I/data cycles for both ISAs, preserve inherited N/S, and update it
//!    when the body or a refill ends. Preserve execute PC for debug/BIOS
//!    context separately from predicted next fetch PC. Normal execution
//!    clears bit 0 in the PC before fetch/operand use as in \[G1]; keep
//!    the different raw target handling at refill. Emit IRQ/SWI/UND
//!    entry and all branch/return refills as schedulable phases. Share
//!    bank architecture; add GBA invalid-mode state and user-bank
//!    conflict handling to `switch_mode`, register access and SPSR reads.
//!
//! 4. **`arm.rs`: migrate handlers and decode.** `arm_dp` currently
//!    charges the register-shift I before `advance`; issue F first and
//!    read Rs with the earlier PC, then Rn/Rm with the later PC. Defer
//!    write-back and destination commits to their transfer/idle phases.
//!    For `arm_single`/`arm_half`, commit enabled load write-back after
//!    the data beat before I (including base/destination alias), then
//!    commit the loaded value after I, and use user privilege for T forms.
//!    Replace odd LDRSH's read-half-and-select with a byte request.
//!    `arm_swp` holds its loaded value through the locked write and I.
//!    Convert `block_transfer` to an ascending, resumable per-register
//!    cursor. Move ARM load write-back from before the first transfer to
//!    after it and before its destination commit. Cover PC/list/base
//!    and S-bit ordering in GBA-5, including restoring CPSR before
//!    return refill and starting the user-bank overlap window after I.
//!    Keep table-generated dispatch and add GBA decode choices for the
//!    disputed aliases and I-only slots in GBA-6. Preserve condition
//!    filtering, ordinary status transfers, signed branch offsets and
//!    exception LR/vector rules. Exercise unusual PC operands separately
//!    from the normal instruction cases (U-2603).
//!
//! 5. **`thumb.rs` and `alu.rs`: apply GBA-specific operand and cycle
//!    rules.** Move register-shift I after F, use GBA-4 byte requests for
//!    odd signed halfword loads, and give Thumb block/PUSH/POP the
//!    separate write-back and empty-list phases of GBA-5. Keep the
//!    halfword BL phases interruptible at their instruction boundary.
//!    Keep 0xDE conditional-AL and 0xDF SWI, apply the reserved fallback
//!    explicitly, and refill BX at the selected state's width. Have
//!    `thumb_alu` time MUL from old Rd instead of Rm. Keep
//!    `alu::multiply_cycles`' signed/unsigned cutoffs, add carry behaviour
//!    from GBA-3, and replace forced C=0 in `thumb_alu`, `arm_mul`
//!    and `arm_mul_long` for GBA. Take operand/accumulator snapshots before
//!    starting the multiply's I work and commit flags/result once.
//!
//! 6. **Synthetic acceptance.** With no wait, an ARM STR following a
//!    simple ALU starts with S fetch then N write and leaves N for the
//!    following ALU fetch. A Thumb odd LDRSH must trace a byte at the odd
//!    address. A Thumb MUL with old Rd=1 and Rm=0x80000000 takes one I,
//!    while swapping initial values takes four. A three-beat block can
//!    be cut after beat one and DMA interposed before beat two. Assert
//!    that each write commits once, only DMA owns its writes, CPU I work
//!    can overlap DMA, and lock excludes DMA between SWP data beats.
//!    For IRQ, exercise entry from both widths, an N inherited from a
//!    load, line changes during wait/DMA, MSR masking/unmasking and
//!    refill after SUBS return. Verify architectural state, bus trace
//!    (nominal and board-resolved), continuation and observation parity.
//!    #482 owns the existing ARM7TDMI vectors, jsmolka ARM/Thumb and
//!    hashed ARMWrestler/FuzzARM gates, plus the throughput bench.
//!
//! ## `ARMv3` section boundary
//!
//! ARM60 (3DO) and ST018 (SNES) use the sibling `armv3` variant. Their
//! instruction decode, PSR/26-bit modes, exception, endian and bus
//! integrations belong to the respective family specs and plans.
//!
//! ## GBA known unknowns
//!
//! - U-2600 — IRQ assertion, deassertion and mask-latch ordering on wait/DMA edges.
//! - U-2601 — user-bank LDM conflict with banked write-back and SPSR access.
//! - U-2602 — SWP/SWPB lock pin timing relative to DMA grant.
//! - U-2603 — reserved decode, invalid modes, and unpredictable PC/PSR operands.
//! - U-2604 — empty Thumb POP/LDMIA refill timing and low PC bits.
//! - U-2605 — internal and unaligned logical address pins on AGB.
//! - U-2606 — reset release to first BIOS fetch.
//!
//! ## GBA references
//!
//! - G1. `NanoBoyAdvance` `55b5cf0ae3d929582ac5bfd486558173502b8354`
//!   (tie-breaker), prefix `src/nba/src/`: `arm/arm7tdmi.hh:36–134,147–185,188–244`
//!   (dispatch, bank, exception and refill), `arm/handlers/handler32.inl:23–66,180–455,471–694`,
//!   `arm/handlers/handler16.inl:110–192,209–252,255–614`,
//!   `arm/handlers/arithmetic.inl:23–132`, `arm/handlers/memory.inl:4–70`,
//!   `arm/tablegen/gen_arm.hh:30–114`, `arm/tablegen/gen_thumb.hh:125–149`,
//!   `bus/bus.cc:87–108,184–205,300–311`, `bus/timing.cc:9–31,33–112,134–160`,
//!   and `hw/irq/irq.cc:62–159`.
//! - G2. Mesen2 `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`
//!   (differential oracle), prefix `Core/GBA/`: `GbaCpu.cpp:100–209,323–332`,
//!   `GbaCpu.Arm.cpp:16–32,193–276,417–518`, `GbaCpu.Thumb.cpp:109–144,176–211,285–397,502–521`,
//!   `GbaCpuMultiply.h:87–149,186–292`, `GbaMemoryManager.cpp:68–149,667–711`.
//! - G3. GBATEK, local `gbatek.htm`, SHA-256
//!   `d22096bb7a35d5ada5f345c9d8e38d011d6e39d7e9292b76d09509579865ac4d`,
//!   lines 3389–3518 (IRQ and BIOS dispatch), 3529–3668 (WAITCNT and prefetch),
//!   [GBA reference](https://problemkaputt.de/gbatek.htm).
//! - G4. zayd and calc84maniac, [ARM7TDMI multiply carry hardware research](https://bmchtech.github.io/post/multiply/),
//!   2024-10-22, article sections on the Booth carry-save array, early
//!   termination, and the final barrel-shifter carry (web lines 213–386,
//!   390–528). G1 and G2 draw on this same research for carry.
//! - G5. mGBA `c63a312f61a6e48ba3d10b63aa6e9344f0f7801c`,
//!   `src/arm/isa-thumb.c:235,293–375`, `src/arm/isa-arm.c:323–346,521–551`.
//!   `SkyEmu` `c40cef7797143a37ae57dc771cd32899e02191f9`,
//!   `src/arm7.h:1127–1158` agrees on short ARM timing and preserves C.
//!   The GBA carry default follows G1/G2 and the common hardware research.
//! - G6. ares `99a40a48677075c4b6b120ef69c656fe48fbed98`,
//!   `ares/component/processor/arm7tdmi/instruction.cpp:7–32` and
//!   `ares/component/processor/arm7tdmi/instructions-thumb.cpp:131–151,203–225`.
//! - G7. jsmolka `a7113b67e63f83a9b321696ddd7042ccfad6c881`,
//!   `arm/single_transfer.asm:67–95` (alignment expectations). mGBA suite
//!   `e6942030d25ffe3ba76c72b73a86da073ec857cc`, `src/timing.c:349–419`
//!   (test expectations for block load timing and region crossings).
//!   Test source was inspected without a hardware run.
//! - G8. ARM, [ARM7TDMI Data Sheet, DDI 0029E](https://blogs.igalia.com/aboya/files/2025/08/ARM7TDMI-Manual-1995.pdf),
//!   (Igalia blog mirror), §§3.8, 4.7–4.12, chapter 5, §§6.2–6.9, 7.6 and chapter 10
//!   (first-hand check for architecture, nominal timing and bus signalling).
