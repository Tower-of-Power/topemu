// SPDX-License-Identifier: MPL-2.0
//! `top-cortexm` — a user-level Cortex-M core (`Armv6-M` and `Armv7-M` Thumb) for the Atari 2600
//! ELF cartridges (issue #1146 specifies it; issue #1147 implements it; the cartridge that
//! drives it is #425 and is specified in `crates/top-a2600/src/cart/elf.rs`).
//!
//! **Status.** Implemented by #1147 from this header, the two Arm manuals listed in the
//! references, the cartridge header and tests; no emulator's source was opened. Tiers T0 and
//! T1 are in; T2 (DSP) and T3 (FPU) are not and stop with `Undefined`. The implementation
//! notes below record every place where the header left a choice.
//!
//! # Used in
//!
//! The ELF cartridge class of the Atari 2600 (`PlusCart`, `UnoCart-2600`, Chameleon): the program
//! is C compiled for `Armv6-M` and runs on a real Cortex-M4F on the hardware \[1]\[6]. Nothing else in
//! the project needs it today.
//!
//! # Where the core lives (decision)
//!
//! **A new crate, `top-cortexm`, with foundation dependencies only.** Reasons, in order of weight:
//!
//! 1. **Different architecture, not a mode.** `top-arm` is the `ARMv4T` ARM7TDMI: two instruction
//!    states, seven modes with banked registers, a CPSR, exception vectors, the ARM instruction
//!    set decoded by table, and a bus that reports N/S/I cycles \[`top-arm` `armv4t`]. The Cortex-M
//!    cores are Thumb-only with one register file, an `xPSR` that carries IT state, a 16-bit and
//!    32-bit mixed decoder, optional DSP and FPU, a different cycle model and a nested exception
//!    model. A shared type would hold two disjoint state machines behind one name.
//! 2. **Parallel ownership.** `top-arm` is shared with the Game Boy Advance and 3DO plans and its
//!    headers are edited by those milestones; adding a second architecture there multiplies
//!    merge conflicts and widens a shared review for a 2600-only phase-7 feature.
//! 3. **Dependency hygiene.** GBA and 3DO builds should not link a Thumb-2 and FPU decoder they
//!    never use, and `top-a2600` should name a core whose scope matches the cartridge. The
//!    crate needs only `top-state` (savestate `Pod`), as `top-arm` does, added by #1147 (the stub declares no dependency); the architecture lint
//!    registers it as a chip crate (foundation dependencies only, no family or `top-core` edge).
//! 4. **Little to share.** The 16-bit Thumb encodings are common to both, but the `ARMv4T` Thumb
//!    semantics differ in exactly the places that matter here (see "Differences from `top-arm`"),
//!    so a shared decoder would be full of `if`s on the architecture. The overlap is better used
//!    as a **test oracle** (section "Test strategy").
//!
//! Rejected alternatives: a feature or a `Profile` type parameter inside `top-arm` (reason 1 and
//! 2); putting the core in `top-a2600` (the core is a CPU with its own tests and no cartridge
//! knowledge, and the family crate must stay a place for boards); a standalone `top-thumb2`
//! shared by both (reason 4).
//!
//! # Scope and tiers
//!
//! What matters is what ELF programs execute. The vendor build recipe for the programs compiles
//! with `-march=armv6-m`, links `libgcc` for helpers such as division and long multiply, and
//! strips attributes \[6 `ElfTests` makefiles]. The hardware core is a Cortex-M4F, so a program built
//! for `-mcpu=cortex-m4` would run there, and Gopher2600 executes `Armv7-M` including the FPU
//! while Stella executes a Cortex-M0 subset \[3]\[4]. The core therefore has four tiers and the
//! cartridge selects the highest one the image needs:
//!
//! ```text
//! tier  contents                                                        required  evidence
//! T0    Armv6-M: all 16-bit Thumb, hints, CPS, BKPT/SVC/UDF as stops;    yes       hardware recipe,
//!       the 32-bit forms BL, DMB/DSB/ISB, MRS/MSR (stored registers)              Stella, Gopher2600
//! T1    Armv7-M integer: every Thumb-2 encoding of the integer core,     yes       Gopher2600, the
//!       IT, CBZ/CBNZ, MOVW/MOVT, SDIV/UDIV, bit-field, TBB/TBH, wide                 hardware core
//!       loads and stores, long multiplies, saturate, unaligned single
//!       accesses                                                                  (U-3110)
//! T2    Armv7E-M DSP extension (SIMD add and subtract, saturating add,   no        Gopher2600 partly
//!       halfword multiplies, USAD8, SEL, ...)                                      (U-3110)
//! T3    FPv4-SP-D16 single precision FPU, S0-S31, FPSCR                  no        Gopher2600
//!                                                                                  (U-3110)
//! ```
//!
//! T0 and T1 are one deliverable of #1147 (both are straightforward and the decoder is shared).
//! T2 and T3 are optional follow-ups gated on U-3110; an unimplemented instruction must stop
//! the core with `Undefined` rather than guess. The interface does not change with the tier.
//! No floating-point type may appear in the core (`f32` and `f64` are banned in this layer by
//! the lint): a T3 FPU is **integer soft-float**, bit-exact IEEE 754 binary32 with the
//! round-to-nearest-even default and the `FPSCR` modes the manual defines.
//!
//! # Architectural state
//!
//! 1. **Registers.** R0 to R12 general, SP (R13, always the main stack pointer: `CONTROL.SPSEL`
//!    reads and writes are stored but select nothing), LR (R14), PC (R15). `xPSR` is split into
//!    the flags N, Z, C, V, Q, the GE field (T2), the IT state, the `T` bit (always 1: a
//!    write of 0 through any path is `InvalidState`), and the exception number (always 0). The
//!    reset values are all zero except `T`. The cartridge sets SP, LR, PC and R0 before each call
//!    \[ELF header section 4.1].
//! 2. **Reading PC.** An instruction reads PC as its own address plus 4. `ADR`, `LDR` (literal)
//!    and `ADD Rd, PC` use that value with bit 1 cleared. All other uses see the plain value.
//!    PC bit 0 reads as 0.
//! 3. **Branch targets and interworking.** `BX`, `BLX`, `POP {..., PC}`, `LDR PC` and `LDM` with PC
//!    treat bit 0 of the target as the Thumb bit; clear means a switch to Arm state, which does not
//!    exist, so the core stops with `InvalidState(target)` (Armv7-M ARM, the `BXWritePC` pseudo-code, recalled; Stella does the same
//!    \[3 CortexM0.cxx:1503-1533]) (consensus, high). **No exception return:** a target with bits
//!    31..28 all one is an ordinary address here (hardware would take an `INVPC` fault); the host
//!    bus decides what is mapped there. The return sentinel of the cartridge relies on this.
//! 4. **Conditional execution.** Conditions of 16-bit and 32-bit branches and the `IT` block
//!    follow the Armv7-M rules. The 16-bit data-processing encodings set the flags **only
//!    outside** an IT block, and `ADDS`-family 16-bit forms inside it do not set them. An
//!    instruction that fails its condition inside an IT block still advances the IT state and
//!    costs one cycle.
//! 5. **Hints.** `NOP`, `YIELD`, `WFE`, `WFI`, `SEV` retire as 1-cycle no-ops; `WFI` and `WFE` never
//!    sleep (no interrupt exists). `DMB`, `DSB`, `ISB` retire as no-ops. `PLD` and `PLI` likewise.
//!
//! # Memory system
//!
//! The core owns no memory. Every access goes through the `Bus` the cartridge implements. The
//! interface the implementer should build (names are free, the shape is not):
//!
//! ```text
//! trait Bus {
//!     fn fetch16(&mut self, ctx: &mut HostContext, address: u32) -> Result<u16, Stop>;
//!     fn read8 / read16 / read32 (&mut self, address: u32)           -> Result<uN, Stop>;
//!     fn write8 / write16 / write32 (&mut self, address: u32, value) -> Result<(), Stop>;
//! }
//! impl Cpu {
//!     fn reset(&mut self);
//!     fn registers / set_register / xpsr / cycles accessors;
//!     fn step<B: Bus>(&mut self, bus: &mut B) -> Result<u32, Stop>;       // cycles of that instruction
//!     fn run<B: Bus>(&mut self, bus: &mut B, budget: u64) -> RunResult;   // stops at budget or Stop
//! }
//! ```
//!
//! 1. **Generic, no allocation, no trait objects**, no host time, no randomness (ADR-0004 style
//!    determinism). The core is `no_std` and `forbid(unsafe_code)`.
//! 2. **`HostContext`** gives the bus the register file (read and write) and the retired-cycle
//!    counter during `fetch16`. The cartridge implements its host functions at the fetch of a
//!    stub address by reading R0..R3, writing R0 and returning the encoding of `BX LR` as the
//!    fetched halfword \[ELF header section 4.2]. This is the only host-call mechanism and
//!    needs no support in the instruction decoder. A 32-bit instruction is fetched as two
//!    consecutive `fetch16` calls.
//! 3. **`Stop`** is the single non-instruction result. It carries `Blocked` (the fetch or access
//!    could not complete; **no architectural state changed**, the retired-cycle counter is
//!    unchanged and the same instruction is retried by the next `step`), `Fault` (the bus
//!    refused an address, with the address and the access kind), `Undefined { pc, op }`,
//!    `InvalidState { target }`, `Unaligned { address }`, `Svc(imm8)`, `Bkpt(imm8)`. A stop other
//!    than `Blocked` leaves the core halted at the faulting instruction with registers as before
//!    it, so the debugger can show the cause. A blocked instruction must be restartable at any
//!    point of its execution: perform no write before the last fallible read of the same
//!    instruction, and a block on a multi-register transfer rolls back.
//! 4. **Alignment** follows the Cortex-M4 with `CCR.UNALIGN_TRP` clear (its reset value): only
//!    `LDR`, `LDRH`, `LDRSH`, `STR`, `STRH` and the unprivileged `T` forms of those accept an
//!    unaligned address. Every other load and store (`LDM`, `STM`, `PUSH`, `POP`, `LDRD`, `STRD`,
//!    the exclusives, the FPU transfers) needs natural alignment and an unaligned one is
//!    `Unaligned` \[1 section on unaligned accesses] (official, high). Byte accesses are always
//!    aligned. The Cortex-M0 would fault on all unaligned accesses and Stella does, in the
//!    word and halfword paths of its memory model \[3 CortexM0.cxx:887, 913, 963, 1004]
//!    (single-source); a program built for `Armv6-M` never needs the unaligned forms, so the more
//!    permissive hardware behaviour is safe (U-3122).
//! 5. **Exclusives.** `LDREX` and `STREX` use a one-entry monitor: `STREX` writes and returns 0 when
//!    the previous exclusive load targeted the same address and no other store intervened,
//!    otherwise returns 1 without writing. `CLREX` clears. This is enough for single-threaded
//!    code (T1; low confidence; no known ELF uses it).
//! 6. **Divide by zero.** `SDIV` and `UDIV` return 0 with `CCR.DIV_0_TRP` clear (reset value) \[1 SDIV and UDIV section].
//!
//! # Exceptions and system registers
//!
//! **No exception is ever taken and no system-control register is modelled.** The reasons are the
//! programs (bare-metal leaf code that never installs a handler, never enables an interrupt and
//! never touches the vector table) and the references (neither emulator has an exception model
//! \[3 CortexM0.cxx:459-474; 4 arm/thumb.go:1839-1842]) (consensus, high for the emulators;
//! single-source that no title needs more; U-3122).
//!
//! - `SVC`, `BKPT`, any undefined or unimplemented encoding, `UDF` stop the core with the
//!   matching `Stop`. The cartridge turns each into a program fault.
//! - `MRS` and `MSR` accept `APSR`, `IAPSR`, `EAPSR`, `XPSR`, `IPSR` (reads 0), `EPSR` (reads with
//!   `T` set), `MSP`, `PSP`, `PRIMASK`, `BASEPRI`, `FAULTMASK` and `CONTROL`. Values are stored and
//!   read back; only the flags have an effect. `CPSID i`/`CPSIE i` write `PRIMASK`; `CPSID f`,
//!   `CPSIE f` write `FAULTMASK` (`Armv7-M` only). Anything else is `Undefined`.
//! - The System Control Space (`$E000_E000`..`$E00F_FFFF`: NVIC, `SysTick`, SCB, DWT, MPU) is just
//!   bus addresses. The cartridge may answer a few (Gopher2600 answers the coprocessor access
//!   register, the device id and the memory size words \[4 architecture.go:`AccessHook`]); the
//!   core adds nothing.
//! - **FPU enable.** When T3 exists, the FPU is always enabled; `CPACR` is plain memory
//!   (U-3122).
//! - **Lockup.** None. A fault halts the core; the cartridge reports it.
//!
//! # Instruction subset
//!
//! Semantics, encodings and the unpredictable cases are those of the two Arm manuals
//! (references 5 and 6, "Thumb instruction set encoding" and the alphabetical instruction
//! lists); this header lists what is in and the deviations. Anything not named is `Undefined`.
//!
//! **T0, 16-bit Thumb (ARMv6-M).** `LSL`, `LSR`, `ASR`, `ROR` (immediate and register), `ADD`, `SUB` (register,
//! imm3, imm8, high-register `ADD`, SP forms), `MOV`, `MVN`, `CMP`, `CMN`, `TST`, `AND`, `EOR`, `ORR`,
//! `BIC`, `ADC`, `SBC`, `RSB` (negate), `MUL`, `ADR`, `LDR`/`STR` (immediate, register, literal,
//! SP-relative) in word, halfword, byte and the sign-extending load forms, `LDM`/`STM` with the
//! write-back rule of the manual, `PUSH`/`POP` (with LR/PC), `B` (conditional and unconditional),
//! `BX`, `BLX` (register), `BL` (32-bit), `SXTB`, `SXTH`, `UXTB`, `UXTH`, `REV`, `REV16`, `REVSH`, `NOP`,
//! `YIELD`, `WFE`, `WFI`, `SEV`, `DMB`, `DSB`, `ISB`, `MRS`, `MSR`, `CPSID`, `CPSIE`, `SVC`, `BKPT`, `UDF`.
//! Stella decodes none of the hints, barriers, `MRS`, `MSR`, `CPS` and has a `SETEND`
//! (which Armv6-M has not) that stops \[3 CortexM0.cxx:98-170, 2264-2266]; the hardware core
//! executes all of the above, so T0 does (consensus for the ISA; single-source, medium, for what ELF programs contain; U-3110).
//!
//! **T1, Armv7-M integer.** The 32-bit encodings of: data processing with modified immediate,
//! shifted register and plain binary immediate (`MOVW`, `MOVT`, `ADDW`, `SUBW`, `SSAT`, `USAT`,
//! `BFC`, `BFI`, `SBFX`, `UBFX`, `RBIT`, `CLZ`, `REV*`, `SXT*`/`UXT*` with rotate, `SXTA*`/`UXTA*`);
//! `MUL`, `MLA`, `MLS`, `SMULL`, `UMULL`, `SMLAL`, `UMLAL`; `SDIV`, `UDIV`; single loads and stores with
//! immediate, register, pre-index, post-index and unprivileged forms; `LDM`/`STM`/`PUSH`/`POP` wide,
//! `LDRD`/`STRD`; `LDREX`/`STREX`/`LDREXB/H`/`STREXB/H`/`CLREX`; `TBB`, `TBH`; `B.W`, conditional `B.W`,
//! `BL`; the 16-bit additions `IT`, `CBZ`, `CBNZ`, `MOV` with flags rules of the wide forms; the flag rules of
//! section "Architectural state" note 4. Gopher2600 covers the same groups from the `Armv7-M`
//! tables \[4 arm/thumb2*.go] (single-source, medium).
//!
//! **T2 and T3** are the DSP extension and `FPv4-SP-D16` of the Cortex-M4F manual \[1]\[2]. Gopher2600
//! implements the FPU fully and the DSP extension only in part \[4 `arm/thumb2_32bit.go`,
//! `thumb2_fpu.go`] (single-source); hardware programs built for `-mcpu=cortex-m4 -mfpu=fpv4-sp-d16`
//! would use them (U-3110).
//!
//! # Timing
//!
//! `step` returns the cycles the instruction took. Two profiles exist and the cartridge picks one
//! (`Profile::Unit` or `Profile::M4`); both are exact integers, so the cartridge accounts them in
//! the same exact units (ELF header section 6.1):
//!
//! - **`Unit`**: every instruction costs 1 cycle regardless of kind. This is Stella's model and
//!   it is how the abstract "300 MIPS" setting works \[3 CortexM0.cxx:822-846; ELF header ref. 1 CartELF.cxx:
//!   372-376] (single-source, medium).
//! - **`M4`** (default): the Cortex-M4 cycle counts of the Technical Reference Manual with a
//!   zero-wait-state memory and perfect fetch. The numbers below come from a secondary excerpt of
//!   the manual's tables 3-1, 3-2 and 7-1 and from a Cortex-M4F instruction summary \[7]; the
//!   primary manual was not opened (medium to low confidence; U-3112). `P` is the refill after
//!   a change of PC, 1 to 3 in the manual; the model fixes **P = 3**, the safe (slow) end.
//!
//! ```text
//! class                                                        cycles
//! data processing, moves, shifts, extends, bit field, hints,   1
//!   MRS/MSR/CPS, barriers (ISB 1 + P), IT, not-taken branch
//! MUL, MLA, MLS, SMULL, UMULL, SMLAL, UMLAL                    1   (the manual's table said 2 and its errata 1; reported by the excerpt \[7])
//! SDIV, UDIV                                                   6   (2..12 in the manual; fixed, U-3112)
//! LDR, LDRB, LDRH, LDRSB, LDRSH, STR, STRB, STRH (any form)    2   -1 if pipelined behind a load (note 1)
//! LDRD, STRD                                                   3
//! LDM, STM, PUSH, POP of n registers                           1 + n   (+P when PC is loaded)
//! B taken, BL, BX, BLX (register), conditional B taken         1 + P
//! CBZ, CBNZ                                                    1 not taken, 1 + P taken
//! LDR into PC                                                  2 + P
//! TBB, TBH                                                     2 + 1 + P
//! unaligned single access                                      +1 (halfword at odd address, word at halfword-aligned address),
//!                                                              +2 (word at odd address)
//! FPU (T3): arithmetic, VMOV, VCVT, VCMP, VMRS 1;  VMLA/VFMA 3; VLDR, VSTR 2;  VLDM, VSTM, VPUSH, VPOP 1 + n;  VDIV, VSQRT 14
//! ```
//!
//! 1. **Load pipelining.** A single load or store that follows a single load, where the
//!    first load's destination register is not used in the second access's address, costs one
//!    cycle less. Nothing pipelines behind a store or in front of or behind `LDM`, `STM`, `LDRD`,
//!    `STRD`. (Manual, section 3.3.3, via excerpt \[7]; medium.)
//! 2. **No wait states, buses or flash model.** Fetch, SRAM, core-coupled RAM and flash cost
//!    the same. The real part has flash wait states hidden by a prefetch and an accelerator, and
//!    bus contention between instruction fetch and data (an `LDR` literal may add a cycle)
//!    \[7]. They are not modelled (U-3112).
//! 3. **A host call** costs the branch into the slot (`BL`, 1 + P) and the `BX LR` the cartridge
//!    supplies (1 + P); nothing else. A blocked `step` returns no cycles.
//!
//! # Differences from `top-arm`
//!
//! ```text
//! item                         top-arm (ARM7TDMI, ARMv4T)                   this core (Armv6-M / Armv7-M)
//! states and modes             ARM and Thumb states, 7 modes, banked regs    Thumb only, one register file
//! status register              CPSR with mode bits, I/F/T                    xPSR: NZCVQ GE IT T, exception number 0
//! Thumb BL                     two instructions (prefix, suffix) that        one 32-bit instruction; BLX label does
//!                              execute separately; BLX label n/a on 7TDMI    not exist
//! hi-register MOV/ADD/CMP      do not set flags (CMP does)                   same; flag rules differ only inside IT
//! SWI / SVC                    traps to vector 8, supervisor mode            stops; no vector
//! unaligned word access        rotates the loaded word                       single accesses allowed; LDM etc fault
//! LDM/STM base in list         ARMv4T rules                                  Armv6-M/v7-M rules (writeback, unpredictable)
//! Thumb flag setting           ADD/SUB/shifts always set flags (low regs)    16-bit forms set flags outside IT only
//! Thumb-2, IT, CBZ, MOVW/MOVT  none                                         tier T1
//! multiplies                   MUL variable cycles (1..4 m)                  MUL 1 cycle; long multiplies 1; no SWP
//! bus                          N/S/I cycle protocol with wait states         per-access Result, cycle counts per instruction
//! exceptions, vectors, NVIC    vectors 0..$1C, IRQ/FIQ lines                 none (stop)
//! ```
//!
//! Where an instruction's result is the same on both (the `ARMv4T` and Armv6-M ALU forms that set
//! flags the same way), the existing Thumb vectors of `top-arm` are a valid cross-check
//! (section below).
//!
//! # Test strategy
//!
//! No public single-step vector set for the M profile is known to us. Evidence has to be built
//! from sources we write, assembled with the toolchain below.
//!
//! - **Toolchain.** `llvm-mc -triple=thumbv6m-none-eabi` and `-triple=thumbv7m-none-eabi`
//!   (and `thumbv7em` with `-mattr=+dsp`, `+vfp4sp`) assemble the sources; `llvm-objdump -d`
//!   disassembles for review; `clang --target=thumbv6m-none-eabi -mcpu=cortex-m0plus -Os
//!   -ffreestanding -fno-unwind-tables -c` covers small C programs (Section "Test strategy" of
//!   the ELF header lists the exact commands and notes that `ld.lld -r` is absent). LLVM 23 is
//!   installed on the build machine. Sources, committed objects or raw instruction words, and
//!   `SHA256SUMS` live under `testroms/a2600/elf/core/` (CORE1 style).
//! - **Instruction tests.** Each test is a short straight-line program, generated from an
//!   `.s` file, that runs on a flat test bus and ends in `BKPT`; the harness compares the
//!   register file, flags and a memory window with expected values **written by hand from the
//!   manual's pseudo-code**, never copied from the core's output. One test per instruction
//!   form and per corner (shift by 0, 31, 32 and 33, carry-in cases, overflow cases, signed and
//!   unsigned division including zero and `INT_MIN / -1`, bit-field widths of 1 and 32, `IT`
//!   with every condition and with mixed `T`/`E`, `LDM` with the base in the list, `POP` and
//!   `LDM` into PC, `TBB`/`TBH`, saturation flags, `MOVW`/`MOVT` pairs).
//! - **Self-checking cross tests.** Programs that compute one result by two independent
//!   paths and write a pass signature: `MUL` against a shift-and-add loop, `UDIV`/`SDIV` against
//!   a restoring division loop in plain `T0`, the 16-bit form against the 32-bit form of the
//!   same operation, `ROR`/`LSL` carry against a bit-by-bit model, `REV*`/`SXT*` against shifts.
//! - **Differential run against `top-arm`.** For the `T0` ALU, load/store, push/pop and
//!   conditional-branch instructions whose semantics coincide with `ARMv4T` Thumb, drive the same
//!   operands through both cores and compare results and flags. ADR-0004
//!   section 11 counts dev dependencies, so a chip crate may not depend on `top-arm` even for
//!   tests: the run lives in `crates/top-vectors/tests/cortexm_vs_arm_thumb.rs`, the home of
//!   the cross-chip tests, and `top-cortexm` itself depends on `top-state` only. Its
//!   `SingleStepTests` vectors (`crates/top-arm/tests/vectors.rs`) may be adapted for the overlap.
//! - **Timing tests.** Short sequences with the counts of the table above (a load pair, a
//!   `PUSH` of 4 registers, a taken and a not-taken branch, an unaligned word load) in the `M4`
//!   profile, and 1 per instruction in `Unit`. The expected values are derived from this
//!   header, so they test the implementation of the table, not the table.
//! - **Blocking tests.** A bus that blocks on the second read of an `LDM`, `POP`, `LDRD` and a
//!   `BL`: the registers, SP, flags and the cycle counter must equal their values before the
//!   instruction, and a retry must complete correctly.
//! - **Determinism and savestate.** Run a program straight and split at every instruction
//!   boundary with a `Pod` save and restore in between; all state must match. Full state is the
//!   register file, `xPSR` pieces, IT state, special registers, monitor, the cycle counter and
//!   (T3) the FP register file and `FPSCR`.
//! - **Cartridge-level evidence.** The ELF loader and host-call tests are in the cartridge
//!   header and exercise this core through real compiler output (C built with the commands
//!   above), including `libgcc`-style helpers written in assembly in our own source.
//! - **Not tested here.** Cycle accuracy against silicon (needs a cycle counter capture on a
//!   real board, queued under U-3112 and U-3124), the DSP extension (T2) and the exception
//!   system (not modelled).
//!
//! # Implementation notes (#1147)
//!
//! Choices the header left open, and the places where this implementation is stricter than the
//! manual. Each is covered by a test.
//!
//! 1. **Working copy.** `step` executes on a copy of [`State`] and commits it only when the
//!    instruction completes, so every stop leaves the registers, flags, IT state and cycle
//!    counter as they were. Memory is the exception: writes the instruction already issued
//!    stay. A blocked store of several words is therefore re-issued from its first word on
//!    retry, with the same values. Loads read everything into temporaries before any register
//!    changes. Register writes a bus makes through `HostContext` during a fetch are
//!    outside this guarantee: a host call that writes R0 and then blocks on the second
//!    halfword of a 32-bit instruction would run again on retry (the cartridge's stubs are
//!    16-bit).
//! 2. **Unaligned splitting.** The bus only ever sees aligned addresses. An unaligned `LDR`,
//!    `LDRH`, `LDRSH`, `STR` or `STRH` is split into little-endian pieces (byte, halfword, byte
//!    for a word at an odd address) and a fault reports the address of the piece.
//! 3. **SP.** R13 is the main stack pointer: `MSR MSP` and `MRS MSP` read and write R13, `PSP`
//!    is a separate stored value. Bits 1..0 of SP are not masked (the manual leaves them
//!    should-be-zero-or-preserved).
//! 4. **`MRS` of the status registers.** `APSR` and `IAPSR` return the flags and GE field;
//!    `EAPSR` and `XPSR` return them with `T` (bit 24) set; `IPSR` returns 0; `EPSR` and
//!    `IEPSR` return only `T`. IT bits never show through `MRS` (the debugger accessor
//!    `Cpu::xpsr` shows them). `MSR` to `IPSR`, `EPSR` and `IEPSR` is ignored; `MSR` to the
//!    flags honours the two mask bits (nzcvq and GE). `BASEPRI_MAX` is `Undefined`.
//! 5. **`ADD Rd, PC`.** The register form `ADD Rdn, Rm` with `Rm` = PC reads the plain value
//!    (instruction address + 4); only `ADR`, the literal loads and `ADDW`/`SUBW` with `Rn` = PC
//!    align it down to a multiple of four. `MOV PC` and `ADD PC` are ordinary branches (no
//!    interworking check, bit 0 ignored); `BX`, `BLX`, `POP`, `LDM` and `LDR` into PC check it.
//! 6. **Unpredictable encodings.** Where the manuals say UNPREDICTABLE (SP or PC as an operand
//!    where it is not allowed, a base register in a 32-bit register list (the 16-bit `LDM` and
//!    `STM` follow the manual's write-back rule), `IT` inside an IT block,
//!    a branch that is not last in an IT block, overlapping `LDRD` registers, a write-back
//!    that overwrites its own source, and so on) the core stops with `Undefined`. The manuals
//!    allow any behaviour there and no compiler emits them.
//! 7. **Skipped IT slots.** An instruction whose condition fails inside an IT block is fetched
//!    (a 32-bit one as two halfwords) and retired in one cycle, but it is not decoded further:
//!    an undefined encoding in a skipped slot is not reported.
//! 8. **Stops are unconditional.** `SVC`, `BKPT` and `UDF` stop the core only when they
//!    execute; in an IT block they follow the condition like any instruction.
//! 9. **Costs the table does not list.** `LDREX` and `STREX` (all sizes) cost 2 like a single
//!    load or store and never pipeline; `PLD` and `PLI` and the other memory hints cost 1;
//!    `CLREX`, `DMB` and `DSB` cost 1; `ISB` costs 1 + P; `MOV PC` and `ADD PC` cost 1 + P;
//!    `LDRT` and `STRT` cost like `LDR` and `STR`. A single load into R0..R14 sets the pipelining
//!    history; every other instruction, including one skipped in an IT block, clears it.
//! 10. **Exclusives.** Any store, including the `STREX` that uses it, disarms the monitor.
//!     `LDREX`/`STREX` need natural alignment for their size.
//! 11. **Savestate.** [`State`] is a `Pod` value with append-only field ids. The chunk that
//!     carries it belongs to the cartridge (#425), which adds the identity row. The pipelining
//!     history (`last_load`) and the exclusive monitor are part of it.
//! 12. **Interface.** `Cpu::new(Profile)`, `reset`, `registers`, `set_register` (R15 drops
//!     bit 0), `xpsr`, `set_xpsr` (refuses a clear `T`), `cycles`, `state`, `restore`
//!     (validates), `step` and `run` (a budget in cycles; the last instruction may overshoot).
//!     `HostContext` reads and writes R0..R14 and reads the retired cycles during a fetch.
//! 13. **Tiers.** `SXTAB`, `SXTAH`, `UXTAB` and `UXTAH` are in the DSP extension of the
//!     Armv7-M manual but this header lists them under T1, so they are implemented in T1.
//!     The other DSP encodings, the coprocessor space (FPU) and `BASEPRI_MAX` stop with
//!     `Undefined`.
//!
//! # Known unknowns
//!
//! - U-3110: the instruction set tier that real ELF programs need.
//! - U-3112: the Cortex-M4 cycle model and the host-call cost.
//! - U-3122: exceptions, system registers, alignment faults and FPU enable.
//! - U-3124: no hardware validation corpus for ELF timing.
//!
//! # References
//!
//! 1. *Cortex-M4 Devices Generic User Guide* (Arm DUI 0553A), instruction set, programmer's
//!    model, exceptions, FPU and unaligned-access sections (public PDF read in part).
//! 2. *Armv7-M Architecture Reference Manual* (Arm DDI 0403), parts A (application level) and B
//!    (system level); recalled, not opened in this session.
//! 3. Stella `src/emucore/CortexM0.hxx` and `.cxx`, commit
//!    `6c074b814c5f02e87dcd4f77f2df0c3c023a4e60`: a Thumb interpreter derived from David Welch's
//!    public-domain "Thumbulator", one cycle per instruction, no exceptions. Family reference
//!    emulator.
//! 4. Gopher2600 `hardware/memory/cartridge/arm/` (`arm.go`, `thumb.go`, `thumb2*.go`,
//!    `cycles*.go`, `architecture/architecture.go`) at `ad4c8d52bc797dff10d2a2c8e95a0de679235fa2`.
//! 5. *Armv6-M Architecture Reference Manual* (Arm DDI 0419); recalled, not opened.
//! 6. `crates/top-a2600/src/cart/elf.rs` header, references 1 to 6.
//! 7. Cortex-M4 instruction timing excerpt of the Cortex-M4 TRM (tables 3-1, 3-2, 7-1 and
//!    section 3.3.3) from a university course handout and *Cortex-M4F Instructions* summary
//!    (R. Lewis, 2020), both secondary; the TRM itself is Arm DDI 0439.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::too_many_lines,
    clippy::verbose_bit_mask,
    reason = "register arithmetic masks and reinterprets 32-bit words on purpose; operand \
              names follow the instruction formats and the decoder is one table per group"
)]

pub mod alu;
mod bus;
mod cpu;
mod ctx;
mod exec16;
mod exec32;
mod state;

pub use bus::{Access, Bus, HostContext, Stop};
pub use cpu::{Cpu, RunResult};
pub use state::{NO_LOAD, Profile, State};
