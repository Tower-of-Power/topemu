// SPDX-License-Identifier: MPL-2.0
//! Sharp SM83 — the Game Boy CPU core (LR35902; DMG-CPU, MGB, SGB, CPU CGB, CPU AGB).
//!
//! # Used in
//!
//! Game Boy (DMG, DMG-0 and later blobs), Game Boy Pocket and Light (MGB), Super
//! Game Boy and Super Game Boy 2 (the SM83 inside the cartridge-slot adapter),
//! Game Boy Color (CGB, all CPU revisions) and the Game Boy Advance in its
//! Game Boy compatibility mode (AGB, AGS). All of them execute the same
//! instruction set and the same M-cycle bus sequences. They differ in the points
//! listed in §3 (OAM corruption bug, speed switch, HALT sampling phase, the
//! DI question). Model names are the project's console profiles (plan D2), not
//! CPU die names. \[1]\[4]\[5]\[10] (consensus for the shared ISA, single-source
//! (`SameBoy`) per model where a difference is claimed).
//!
//! The CPU is a core inside a system-on-chip. It has no pins of its own that a
//! cartridge sees: the board (`top-core::gb`) owns the bus decode, the interrupt
//! flag register, the timer, the joypad matrix and the clock. This header defines
//! what the core does on each M-cycle and what it asks of the board. Everything
//! the board answers (memory maps, DMA, timer, joypad, PPU windows) belongs to
//! R-SYS, R-PPU and R-BOOT.
//!
//! # Overview
//!
//! An 8-bit processor with a 16-bit address bus, a little-endian 16-bit stack and
//! program counter, and one memory transfer per M-cycle (consensus \[3]\[4]\[5]).
//! There is no port space and no interrupt-acknowledge cycle. The registers are
//! `A F B C D E H L SP PC` plus the interrupt master enable `IME`, and the
//! internal instruction register `IR` and temporaries. Compared with the Z80 it
//! has no prefix other than `CB`, no shadow registers, no `IX`/`IY`, no `DJNZ`,
//! `EX`, block, `IN` or `OUT` instructions and no parity, overflow or sign flag.
//! The flags are Z, N, H and C in the high nibble of `F`; the low nibble reads as
//! zero in every case (consensus \[1]\[2]\[4], hw-claimed by `acceptance/bits/reg_f` \[10]).
//!
//! Clock. The crystal is 4,194,304 Hz. One M-cycle is four clocks (T-cycles) in
//! normal speed and four CPU clocks of 8,388,608 Hz in CGB double speed
//! (consensus \[3]\[4]; the speed rules are §9). In the project time base
//! (plan D2, 2^24 Hz ticks) an M-cycle is 16 ticks in normal speed and 8 in
//! double speed, and the core never counts ticks itself: the board returns the
//! cost of each cycle (§11).
//!
//! Fetch/execute overlap. Every instruction needs one M-cycle for its opcode
//! fetch, and the fetch of the next opcode shares the last execute M-cycle of
//! the current one, so memory is touched exactly once per M-cycle and a
//! read result cannot be used in the cycle that reads it (consensus
//! \[4]\[5], die-derived). **This header numbers the cycles of an instruction the way
//! the `SingleStepTests` vectors do** \[2]: row 0 is the fetch of its own opcode at
//! the address `PC`, and the instruction ends when its last row ends, before
//! the next opcode's row 0. The two numberings give the same bus timeline,
//! shifted by one cycle \[4] (consensus, checked below against all 500 vector
//! files).
//!
//! Evidence tags follow `docs/process/CLEAN-ROOM.md`: **consensus** (two or more
//! independent accurate sources agree), **single-source (X)**, **hw-claimed** (a test
//! ROM's own header reports a pass on named hardware; it is single-source (test author)
//! until a run log exists) and **die-derived** (a write-up of decapped decode logic,
//! secondary, \[5]). A claim without a tag is consensus.
//!
//! Terms. `F`: opcode fetch, a read at `PC` that increments `PC` (also reads the
//! second opcode byte of a `CB` pair). `R[x]`, `W[x]`: a read or a write whose
//! address is `x`. `I[x]`: an internal M-cycle with no memory transfer where the
//! address bus carries `x`. `I`: an internal M-cycle where the address is not
//! driven by the incrementer-decrementer (IDU) in any reference, so no OAM
//! corruption event can come from it. Addresses use values at the start of the
//! instruction (`PC` = the address of the opcode, `PC+1`/`PC+2` the operand bytes,
//! `SP` before any decrement, `nn` the 16-bit operand, `n` the 8-bit operand).
//!
//! # Register / port map
//!
//! ```text
//! Register   Bits     Notes
//! A          7..0     accumulator
//! F          7..4     Z N H C. Bits 3..0 always 0, including after POP AF
//! B C D E    7..0     pairs BC, DE; also 8-bit
//! H L        7..0     pair HL; also address for (HL), (HL+), (HL-)
//! SP         15..0    stack pointer, wraps modulo 2^16, push = pre-decrement
//! PC         15..0    address of the next byte; wraps modulo 2^16
//! IME        1        internal, not readable; EI/DI/RETI/dispatch change it
//! IR         7..0     opcode latch; the byte after CB is latched here too
//! WZ         15..0    internal operand temporary (not architectural)
//!
//! F bit   7  6  5  4
//!         Z  N  H  C        Z zero, N subtract, H half carry, C carry
//!
//! Interrupt  IE/IF bit  Vector   Source (board)
//! VBlank     0          $0040    PPU enters line 144
//! STAT       1          $0048    PPU STAT sources
//! Timer      2          $0050    TIMA overflow
//! Serial     3          $0058    SIO transfer complete
//! Joypad     4          $0060    P10..P13 falling edge
//! (cancelled)  -        $0000    no enabled request left when the vector is chosen
//! IF $FF0F   bits 4..0 readable/writable, bits 7..5 read 1 (hw-claimed, if_ie_registers)
//! IE $FFFF   all 8 bits store; only bits 4..0 take part (board)
//! ```
//!
//! The vector table is consensus \[1]\[3]\[6]\[9]. The $0000 vector is hw-claimed
//! by `acceptance/interrupts/ie_push` \[10] and described as a special state in the
//! die analysis \[5]. IF/IE storage widths are board facts the core sees only
//! through the `IE & IF & $1F` level (§11). Registers the core reads or writes
//! through the board are listed in §8, §9 and §11: P1 `$FF00` bits 3..0
//! (STOP wake), KEY1 `$FF4D` (CGB), DIV `$FF04` (reset by STOP), IF and IE.
//!
//! # Behaviour and quirks
//!
//! ## 1. Instruction table
//!
//! The table gives every opcode. Columns: opcodes, mnemonic, length in bytes,
//! M-cycles (a/b = not taken / taken), flags (`Z N H C`: `-` unchanged, `0`/`1`
//! forced, a letter = computed, see §2) and the bus sequence, row 0 first.
//! Every form below was checked row by row against the 244 unprefixed and 256
//! `CB` files of the vector set at commit `f9c30210` \[2] with a throwaway script
//! (not committed). For the 498 forms with a sequence, the number of rows, the kind
//! of each row (read, write, none), the address of each read and write, and which
//! flags are fixed, unchanged or computed all agree on every vector. The address of
//! internal rows is not compared (§10, U-2003). STOP and HALT differ in shape and
//! are marked. **consensus** \[1]\[2]\[4]\[5] for the sequences: the vectors come
//! from ares, and `SameBoy`, gb-ctr and the die write-up give the same order.
//! Blargg's `instr_timing` and `mem_timing` \[11] measure the counts and the access
//! cycle on hardware (hw-claimed).
//!
//! ```text
//! opcodes        mnemonic         len M    flags bus sequence
//! 00             NOP              1   1    ----  F
//! 10             STOP             2   *    ----  F + see §8 (not the vector shape)
//! 01 11 21 31    LD rr,nn         3   3    ----  F R[PC+1] R[PC+2]
//! 02 12          LD (BC|DE),A     1   2    ----  F W[rr]
//! 22 32          LD (HL+|HL-),A   1   2    ----  F W[HL]          HL += 1 or -= 1 in the same cycle
//! 0A 1A          LD A,(BC|DE)     1   2    ----  F R[rr]
//! 2A 3A          LD A,(HL+|HL-)   1   2    ----  F R[HL]          HL += 1 or -= 1 in the same cycle
//! 03 13 23 33    INC rr           1   2    ----  F I[rr]          rr = rr+1; rr is on the address bus
//! 0B 1B 2B 3B    DEC rr           1   2    ----  F I[rr]          rr = rr-1; rr is on the address bus
//! 04 0C 14 1C
//! 24 2C 3C       INC r            1   1    Z0H-  F
//! 34             INC (HL)         1   3    Z0H-  F R[HL] W[HL]
//! 05 0D 15 1D
//! 25 2D 3D       DEC r            1   1    Z1H-  F
//! 35             DEC (HL)         1   3    Z1H-  F R[HL] W[HL]
//! 06 0E 16 1E
//! 26 2E 3E       LD r,n           2   2    ----  F R[PC+1]
//! 36             LD (HL),n        2   3    ----  F R[PC+1] W[HL]
//! 07 0F 17 1F    RLCA RRCA RLA RRA 1  1    000C  F                Z is 0 even if A becomes 0
//! 08             LD (nn),SP       3   5    ----  F R[PC+1] R[PC+2] W[nn] W[nn+1]   low byte first
//! 09 19 29 39    ADD HL,rr        1   2    -0HC  F I
//! 18             JR e             2   3    ----  F R[PC+1] I[PC*]
//! 20 28 30 38    JR cc,e          2   2/3  ----  F R[PC+1] ; taken: + I[PC*]
//! 27             DAA              1   1    Z-0C  F
//! 2F             CPL              1   1    -11-  F
//! 37             SCF              1   1    -001  F
//! 3F             CCF              1   1    -00C  F
//! 40..7F         LD r,r'          1   1    ----  F                except the (HL) and HALT forms below
//! 46 4E 56 5E
//! 66 6E 7E       LD r,(HL)        1   2    ----  F R[HL]
//! 70..75 77      LD (HL),r        1   2    ----  F W[HL]
//! 76             HALT             1   *    ----  F + see §7 (not the vector shape)
//! 80..87         ADD A,r          1   1    Z0HC  F
//! 88..8F         ADC A,r          1   1    Z0HC  F
//! 90..97         SUB r            1   1    Z1HC  F
//! 98..9F         SBC A,r          1   1    Z1HC  F
//! A0..A7         AND r            1   1    Z010  F
//! A8..AF         XOR r            1   1    Z000  F
//! B0..B7         OR r             1   1    Z000  F
//! B8..BF         CP r             1   1    Z1HC  F
//! 86 8E 96 9E
//! A6 AE B6 BE    ALU A,(HL)       1   2    as r  F R[HL]
//! C6 CE D6 DE
//! E6 EE F6 FE    ALU A,n          2   2    as r  F R[PC+1]       same order: ADD ADC SUB SBC AND XOR OR CP
//! C0 C8 D0 D8    RET cc           1   2/5  ----  F I ; taken: + R[SP] R[SP+1] I
//! C9             RET              1   4    ----  F R[SP] R[SP+1] I
//! D9             RETI             1   4    ----  F R[SP] R[SP+1] I    IME = 1 at once (§5)
//! C1 D1 E1       POP rr           1   3    ----  F R[SP] R[SP+1]     low byte first; SP += 2
//! F1             POP AF           1   3    ZNHC  F R[SP] R[SP+1]     F = low byte & $F0
//! C5 D5 E5 F5    PUSH rr          1   4    ----  F I[SP] W[SP-1] W[SP-2]  high byte first; SP -= 2
//! C2 CA D2 DA    JP cc,nn         3   3/4  ----  F R[PC+1] R[PC+2] ; taken: + I
//! C3             JP nn            3   4    ----  F R[PC+1] R[PC+2] I
//! E9             JP HL            1   1    ----  F                the next fetch is at HL
//! C4 CC D4 DC    CALL cc,nn       3   3/6  ----  F R[PC+1] R[PC+2] ; taken: + I[SP] W[SP-1] W[SP-2]
//! CD             CALL nn          3   6    ----  F R[PC+1] R[PC+2] I[SP] W[SP-1] W[SP-2]
//! C7 CF D7 DF
//! E7 EF F7 FF    RST n            1   4    ----  F I[SP] W[SP-1] W[SP-2]   pushes the address after the opcode
//! CB             prefix           2+  see §1b ----  F F[PC+1]
//! E0             LDH (n),A        2   3    ----  F R[PC+1] W[FF00+n]
//! F0             LDH A,(n)        2   3    ----  F R[PC+1] R[FF00+n]
//! E2             LD (C),A         1   2    ----  F W[FF00+C]
//! F2             LD A,(C)         1   2    ----  F R[FF00+C]
//! EA             LD (nn),A        3   4    ----  F R[PC+1] R[PC+2] W[nn]
//! FA             LD A,(nn)        3   4    ----  F R[PC+1] R[PC+2] R[nn]
//! E8             ADD SP,e         2   4    00HC  F R[PC+1] I I
//! F8             LD HL,SP+e       2   3    00HC  F R[PC+1] I
//! F9             LD SP,HL         1   2    ----  F I[HL]
//! F3             DI               1   1    ----  F
//! FB             EI               1   1    ----  F                IME takes effect later (§5)
//! D3 DB DD E3
//! E4 EB EC ED
//! F4 FC FD       (illegal)        1   lock ----  F then the core locks up (§4)
//! ```
//!
//! `PC*` marks the one internal row whose address is not settled (U-2003).
//! `LD (nn),SP`, the `(HL+)` and `(HL-)` forms and `POP`/`PUSH` change their
//! register in the cycle shown, so a later instruction sees the new value.
//! Operands that are 16-bit are fetched low byte first \[2] (consensus). `JR` and
//! `JR cc` add the signed operand to the address after the operand.
//!
//! ### 1b. The `CB` prefix
//!
//! `CB` is a two-byte opcode whose second byte is fetched like an opcode. The
//! two fetches are consecutive M-cycles, and an interrupt cannot be dispatched
//! between them \[5] (single-source, die analysis). The second byte `xxyyyzzz`
//! selects the operation by `xx`/`yyy` and the operand by `zzz` (B C D E H L (HL) A).
//!
//! ```text
//! CB opcodes   mnemonic              M   flags bus sequence (r = register, (HL) = zzz is 6)
//! 00..3F       RLC RRC RL RR SLA     r:2 Z00C  F F[PC+1]
//!              SRA SWAP SRL          (HL):4    F F[PC+1] R[HL] W[HL]
//!              (SWAP is yyy 6: C is 0; every other shift: C is the bit shifted out)
//! 40..7F       BIT b,r / BIT b,(HL)  r:2 Z01-  F F[PC+1]
//!                                    (HL):3    F F[PC+1] R[HL]
//! 80..BF       RES b,r / RES b,(HL)  r:2 ----  F F[PC+1]
//!                                    (HL):4    F F[PC+1] R[HL] W[HL]
//! C0..FF       SET b,r / SET b,(HL)  r:2 ----  F F[PC+1]
//!                                    (HL):4    F F[PC+1] R[HL] W[HL]
//! ```
//!
//! `BIT` has no write and takes one M-cycle less on `(HL)`; the Z flag of `BIT`
//! is the complement of the tested bit. Every `CB` rotate or shift sets Z from its
//! result, unlike the unprefixed accumulator forms. \[1]\[2]\[4] (consensus).
//!
//! ## 2. ALU and flag rules
//!
//! All rules are consensus \[1]\[2]\[4]\[6]\[7]\[9], and the vector set agrees on each of them
//! (the flag summaries behind this section come from the 500,000 final states).
//!
//! - **ADD, ADC.** `H` = carry out of bit 3 of `a + b + c`, `C` = carry out of bit 7.
//!   `ADC` adds the carry flag before testing both. `Z` = result is zero, `N` = 0.
//! - **SUB, SBC, CP.** `N` = 1. `H` = borrow from bit 4: `(a & 15) < (b & 15) + c`.
//!   `C` = borrow: `a < b + c`. `CP` computes the flags of `SUB` and discards the
//!   result. `SUB A` and `CP A` give Z = 1, H = 0, C = 0. `SBC A,A` leaves `C`
//!   as the old carry and `H` equal to it.
//! - **AND** sets H = 1, C = 0; **OR** and **XOR** set H = 0, C = 0; all three have N = 0.
//! - **INC r, INC (HL).** `H` = low nibble of the result is 0. `N` = 0. `C`
//!   unchanged. **DEC** is the mirror: `H` = low nibble of the result is $F, `N` = 1.
//! - **16-bit INC and DEC** change no flag. **ADD HL,rr**: `H` = carry out of bit 11, `C`
//!   = carry out of bit 15, `N` = 0, `Z` unchanged.
//! - **ADD SP,e** and **LD HL,SP+e**: the operand is sign-extended and added to SP
//!   for the result. The flags come from the **unsigned** addition of the low byte
//!   of SP and the raw operand byte: `H` = carry out of bit 3, `C` = carry out of
//!   bit 7, `Z` = 0, `N` = 0. `LD HL,SP+e` leaves SP unchanged.
//! - **RLCA, RRCA, RLA, RRA** clear Z, N and H and put the bit shifted out in C.
//! - **CB shifts and rotates.** `SRA` keeps bit 7. `SLA` fills with 0. `SRL` fills
//!   with 0. `SWAP` exchanges the nibbles and clears C. `Z` follows the result.
//! - **CPL** inverts A, sets N and H. **SCF** sets C and clears N and H. **CCF**
//!   inverts C and clears N and H. Z is untouched by all three.
//! - **POP AF** forces the low nibble of F to zero. **PUSH AF** pushes F as it
//!   stands (low nibble 0).
//! - **LD r,r** with equal registers, including `LD B,B`, change nothing.
//! - 16-bit register arithmetic and `PC` wrap silently at $FFFF.
//!
//! ### 2a. DAA, exactly
//!
//! `DAA` follows `N`. It is a pure function of A, N, H and C and a single M-cycle.
//!
//! ```text
//! N = 0 (after an addition):
//!   adjust = 0;  C' = 0
//!   if H = 1 or (A & $0F) > 9      then adjust |= $06
//!   if C = 1 or A > $99            then adjust |= $60 and C' = 1
//!   A' = A + adjust (mod 256)
//! N = 1 (after a subtraction):
//!   adjust = 0
//!   if H = 1 then adjust |= $06
//!   if C = 1 then adjust |= $60
//!   A' = A - adjust (mod 256);  C' = C unchanged
//! both: Z' = (A' = 0), N' = N, H' = 0
//! ```
//!
//! In the addition branch the test on `A > $99` uses the original A, not A after
//! adding 6. `SameBoy` reaches the same function by a different decomposition (it
//! adds the 6 first, then tests the sum against $9F). A throwaway exhaustive
//! comparison of the two over all 256 values of A and all 16 values of the F high
//! nibble found no difference, and the formulation above reproduces the final A and
//! F of all 1,000 vectors in `27.json` \[1]\[2]\[6]. `acceptance/instr/daa` \[10]
//! covers every input and claims a pass on every model, and `cpu_instrs/01-special`
//! \[11] covers it too. **consensus** \[1]\[2]\[6].
//!
//! ## 3. Models and what differs between them
//!
//! 1. All models share the opcode set, the instruction table and the DAA rule
//!    (consensus \[1]\[2]\[10]).
//! 2. **OAM corruption bug**: DMG, MGB, SGB and SGB2 only. CGB and AGB do not have
//!    it in either mode (Pan Docs \[3]; `SameBoy` turns it off for CGB and AGB,
//!    `memory.c:93–98,196–200` \[1]; Blargg's `oam_bug` readme names the DMG as its target \[11]). Single-source
//!    within each reference that the CGB is immune (U-2003).
//! 3. **Speed switch** and the KEY1 register: CGB and AGB only (§9).
//! 4. **HALT wake sampling phase** inside the wake M-cycle: `SameBoy` samples the interrupt
//!    level 2 T-cycles later on the DMG family than on the CGB family
//!    (`sm83_cpu.c:1625–1634`). Mesen2 documents the same split in a comment
//!    (`GbCpu.cpp:140–166`). `acceptance/halt_ime1_timing2-GS` is claimed to fail on CGB
//!    and AGB \[10]. single-source (`SameBoy`) for the contract, U-2005.
//! 5. **DI timing**: Mooneye's author states DI is delayed on CGB and AGB
//!    (`acceptance/di_timing-GS`: pass DMG/MGB/SGB/SGB2, fail CGB/AGB \[10]). `SameBoy` states
//!    that DI is never delayed, on any model, and that the test fails on CGB for another
//!    reason (`sm83_cpu.c:1345–1350`). The contract is **no delay on any model**
//!    (single-source (`SameBoy`)). Divergence recorded, U-2006.
//! 6. Post-boot register values (A, F, BC, DE, HL, SP, PC) are model-specific and
//!    belong to R-BOOT. The core only needs a way to load them (§12).
//!
//! ## 4. Illegal opcodes
//!
//! Eleven opcodes have no instruction: `D3 DB DD E3 E4 EB EC ED F4 FC FD`. The core
//! fetches the byte (one M-cycle, `PC` advances) and then **locks up**: it never
//! fetches again, so it never reaches an instruction boundary and no interrupt can
//! be dispatched, whatever `IE`, `IF` and `IME` hold. Only a reset recovers.
//! The decode logic yields no micro-operations for these bytes, so execution
//! stalls before the next fetch (die-derived \[5]; `SameBoy`, Mesen2 and mGBA also stop
//! making progress \[1]\[7]\[9]).
//!
//! - The board keeps running (PPU, timer, DMA, serial) while the core is locked;
//!   the core proposes no cycles and reports a `Locked` dormant state (§11).
//! - `SameBoy` and Mesen2 implement the lock as "halted, and IE cleared"
//!   (`sm83_cpu.c:346–351`, `GbCpu.cpp:854–863`). The IE write is an implementation
//!   device, not hardware (single-source, no program can observe it because
//!   locked code cannot read IE). **The core must not write IE.** mGBA instead
//!   re-executes the opcode forever with IME cleared (`gb.c:1115–1130`); nothing
//!   can tell that apart from a lock either.
//! - What the address and control pins do while locked is unknown (U-2002).
//!
//! ## 5. IME, EI, DI and RETI
//!
//! - **State.** `IME` clears at reset. A second one-bit state records that `EI`
//!   has armed the enable. Both are saved.
//! - **EI** arms IME. The decision at the boundary directly after the `EI`
//!   instruction still sees IME = 0, so the next instruction always executes. IME
//!   is 1 for the decision after that instruction. `EI` while IME is 1, or while an
//!   `EI` is already armed, changes nothing. consensus \[1]\[3]\[5]\[10]
//!   (`ei_timing`, `ei_sequence`, `rapid_di_ei`, hw-claimed).
//! - **DI** clears IME **immediately** and cancels an armed `EI`, so `EI` followed by
//!   `DI` never enables interrupts and no dispatch can fall between them. consensus
//!   \[1]\[4]\[10]. The die write-up attributes the immediacy to extra decode logic
//!   that holds dispatch off for the instruction after `DI` \[5]. See §3 item 5 for
//!   the CGB dispute (U-2006).
//! - **RETI** is `RET` followed by `IME = 1` **with no delay**: an enabled pending
//!   request is dispatched at the very next boundary, and the pushed return address
//!   is the one `RETI` just popped. consensus \[1]\[5]\[10] (`reti_timing`,
//!   `reti_intr_timing`, hw-claimed). With several requests pending, each
//!   `RETI` is followed at once by another dispatch that pushes the same address, until
//!   none is left \[5].
//! - Dispatch (§6) clears IME and leaves no armed `EI`. consensus
//!   (constructed from \[1] and the Mesen2 comment `GbCpu.cpp:96–99`).
//! - `EI` immediately followed by `HALT`: the armed enable becomes effective as
//!   `HALT` starts, so `HALT` sees IME = 1 (§7).
//!
//! ## 6. Interrupt dispatch
//!
//! **Decision.** At every instruction boundary the core computes
//! `pending = IE & IF & $1F` from the board. If IME (as it is at that boundary,
//! after the rules of §5) is 1 and `pending` is not 0, the next instruction is replaced
//! by the five M-cycle sequence below. Otherwise the instruction at `PC` executes.
//! The level that counts is the one standing when the last M-cycle of the previous
//! instruction **ends**. A request raised during the opcode-fetch M-cycle of the
//! next instruction waits one more boundary (single-source (`SameBoy`); ares latches
//! earlier inside the cycle, U-2004).
//!
//! ```text
//! M-cycle   bus                         effect
//! D0        F[PC] (discarded)           the fetch the dispatch pre-empts; its data is ignored; PC = PC + 1
//! D1        I[PC+1]                     IDU: PC = PC - 1 (so the pushed address is the preempted one)
//! D2        I[SP]                       IDU: SP = SP - 1 (SameBoy raises the SP-side OAM event in D1, §10)
//! D3        W[SP-1] = PCH               SP = SP - 1. IE is read again after this write
//! D4        W[SP-2] = PCL               SP = SP - 1. Vector chosen; IF bit cleared; PC = vector; IME = 0
//! ```
//!
//! Total five M-cycles including D0, consensus: `intr_timing` \[10] (hw-claimed) and
//! Pan Docs \[3]; the die write-up shows the same cycles with `PC` decremented first and
//! written only in the last push cycle \[5]. The vector fetch is the next instruction's
//! row 0.
//!
//! **Choosing the vector.** After D3 completes the core reads IE again, because the
//! pushed byte can be the IE register itself (`SP = $0000` before dispatch). After D4
//! completes it reads IF. The set `IE_after_D3 & IF & $1F` selects the vector.
//! If the PCL write itself addressed IF (`SP = $FF11` before dispatch), IF is the value
//! **before** that write. If instead the PCH write addressed IF (`SP = $FF10` before
//! dispatch), the new IF value counts. The lowest-numbered bit wins (`VBlank` first). If the set is
//! empty, dispatch is **cancelled**: `PC = $0000`, IF is not modified, IME is 0. Otherwise the winning IF bit
//! is cleared and `PC = $40 + 8 * bit`. A write of IE during D3 can therefore cancel
//! the dispatch or demote it to a lower-priority source; a write of IE during D4 is
//! too late. consensus: `acceptance/interrupts/ie_push` rounds 1–4 \[10] (hw-claimed
//! on every model). ares and Mesen2 re-check after the high push too, but read IF
//! at the same point instead of after the low push (`ares/gb/cpu/cpu.cpp:72–92`,
//! `GbCpu.cpp:70–101`) \[6]\[9]; `SameBoy` `sm83_cpu.c:1671–1700` \[1].
//!
//! The phase inside D3 and D4 at which IE and IF are read, and the exact instant the IF
//! bit clears (`SameBoy` clears it two T-cycles into D4), are
//! single-source (`SameBoy`). U-2004 records them.
//!
//! The die write-up lists an internal NMI vector ($0080) with priority above the
//! IRQs, and says the $0000 vector can also be reached by an interrupt arriving during
//! the STOP wake-up \[5]. No known Game Boy wires an NMI request, so it is **not
//! modelled** (single-source, die-derived). The $0000 vector is modelled only as the
//! cancelled-dispatch result above.
//!
//! Dispatch is not interruptible and also never starts between the two bytes of a
//! `CB` instruction (§1b).
//!
//! ## 7. HALT
//!
//! `HALT` takes two bus reads: the normal fetch of the opcode, and a second read of
//! the next byte at `PC` **that does not increment `PC`**. The byte of the second
//! read goes into the instruction register (die analysis \[5], single-source;
//! `SameBoy` performs the same extra read, `sm83_cpu.c:1034`). Then the core takes the
//! HALT decision from `IE & IF & $1F`, sampled when the fetch M-cycle has completed:
//!
//! ```text
//! pending  IME   outcome
//! no       any   halted. Dormant; the board advances time by M-cycles and wakes the core when
//!                pending != 0 (item 3 below). The core resumes at the byte after HALT.
//! yes      0     HALT BUG: no halt. The next opcode fetch does not increment PC, so the byte
//!                after HALT is read twice (as that opcode, and again as its operand or as
//!                the following opcode). Repeatable.
//! yes      1     no halt. The interrupt is dispatched at once and pushes the address of
//!                the HALT instruction itself, so HALT runs again after the handler returns.
//! ```
//!
//! 1. The "pending, IME 1" row is how `EI` followed directly by `HALT` behaves, because
//!    the armed `EI` becomes effective as `HALT` starts (§5). The second round
//!    (return to `HALT`) is named in Pan Docs \[3] and tested by `SameSuite`
//!    `interrupt/ei_delay_halt` \[12] (hw-claimed). The same row also covers a request that
//!    arrives inside the HALT opcode's own M-cycle with IME already 1. **Single-source
//!    (`SameBoy`, die analysis \[5]), corroborated for the EI case by \[3]\[12].** ares
//!    and Gambatte take the interrupt after HALT without returning to it
//!    (`instructions.cpp:135–139`, `cpu.cpp:1010–1031`), a divergence recorded in §14.
//! 2. **HALT bug with `RST`.** If the byte after a bugged `HALT` is an `RST`, the
//!    pushed return address is the address of the `RST` itself. A bugged `HALT`
//!    followed by `HALT` re-reads that second `HALT` forever: the request that made the
//!    first one bug is still pending and the second does not advance `PC`. It ends only
//!    when the byte the fetch sees changes (`double-halt-cancel` \[13], hw-claimed with
//!    captures on DMG and CGB). consensus \[1]\[3]\[5]\[13].
//! 3. **Wake with IME 0.** The core resumes at `PC` (after `HALT`) without dispatch, and
//!    the pending IF bit is left set. The wake costs nothing extra: execution
//!    continues exactly as a run of `NOP`s would (`halt_ime0_nointr_timing`, hw-claimed
//!    on every model \[10]). **Wake with IME 1.** The dispatch follows (§6) and pushes
//!    the address after `HALT`; `halt_ime1_timing` is hw-claimed on all models \[10].
//! 4. **DMG and CGB wake phase.** Each halted M-cycle samples the pending level once.
//!    `SameBoy` samples at the start of the cycle on CGB and AGB and 2 T-cycles into
//!    the cycle on DMG-family models; the first halted cycle samples at its start on
//!    all models (`sm83_cpu.c:1625–1634`, single-source (`SameBoy`), Mesen2 documents the
//!    same split \[9]). `halt_ime1_timing2-GS` is claimed to fail on CGB and AGB \[10].
//!    U-2005.
//! 5. **HALT bug on CGB.** `SameBoy` states that the bug occurs on CGB in both CGB and DMG
//!    modes (`sm83_cpu.c:1038`); Gambatte makes it DMG-only (`cpu.cpp:1010–1016`)
//!    and spends four cycles instead. The contract is `SameBoy`: **the bug exists on every model**
//!    (single-source (`SameBoy`), Pan Docs agrees \[3]). U-2005.
//! 6. HALT does not stop the timer, the PPU, DMA or serial; the board keeps them running.
//!    The HDMA H-blank trigger remembers the PPU mode at HALT entry (board, R-SYS).
//!
//! ## 8. STOP
//!
//! STOP is a two-byte instruction (`10 xx`, the second byte ignored) whose behaviour
//! depends on three inputs sampled in its second M-cycle: `W`, any of the lower four
//! bits of P1 (`$FF00`) reads 0 for the currently selected key group; `K`, bit 0 of KEY1
//! (`$FF4D`; always 0 on DMG, MGB and SGB); and `P`, `IE & IF & $1F != 0`. `SameBoy`
//! decodes them as below, and the die write-up \[5] agrees for IME = 0 (single-source
//! (`SameBoy`), die analysis for the four-way table).
//!
//! ```text
//! W  P  K     STOP does
//! 1  0  any   no stop mode, no speed switch. Acts as HALT. Both bytes consumed.
//! 1  1  any   no stop mode, no speed switch. Acts as NOP. One byte consumed; the
//!             byte after the opcode executes as an instruction.
//! 0  0  0     stop mode: DIV reset, clocks stopped until W = 1. Both bytes consumed.
//! 0  1  0     stop mode entered but one byte consumed. The die write-up describes a
//!             high-power half-working state here. Wake still needs W = 1.
//! 0  0  1     speed switch (§9). Both bytes consumed.
//! 0  1  1     speed switch (§9) without the pause. One byte consumed.
//! ```
//!
//! - The core first reads `PC` once more (the second opcode byte address) with no
//!   increment; `SameBoy`'s own comment says the timing of this read is unverified.
//! - **Entering stop mode** writes 0 to DIV, and DIV stays 0 while stopped (Pan Docs
//!   \[3]). With IME = 0, `SameBoy` also starts the counter four ticks late to model the reset
//!   signal being held; its own comment doubts that condition.
//! - **Leaving stop mode** (W = 1) takes two more M-cycles. The PPU, VRAM and
//!   OAM access flags, the HDMA latch and DMA restart behave as board services
//!   (U-2000).
//! - The condition `W` can only be true if a P1 select line is low. No P1 write
//!   means no group is selected, all four lines read 1, and `W = 0`.
//! - The recommended CGB procedure (IE = 0, P1 = $30, KEY1 = 1, STOP) only makes `W` and
//!   `P` false, so the switch happens. **Neither is a universal prerequisite**:
//!   with `W = 1` the switch does not happen; with `P = 1` it happens without the
//!   pause.
//! - With IME = 1, a joypad interrupt arriving during wake-up dispatches to $0000
//!   with an unreliable stack pointer in the die write-up \[5]. It is **not
//!   modelled**; U-2000.
//! - No valid game depends on STOP outside the speed switch (Pan Docs \[3]).
//!
//! ## 9. CGB speed switch
//!
//! KEY1 (`$FF4D`): bit 7 (read-only) = current speed (1 = double), bit 0 (R/W) = switch
//! armed. `STOP` with `W = 0` and `K = 1` swaps the speed, clears bit 0 and sets bit 7
//! to the new speed (consensus \[3]\[1]\[6]\[7]\[9]). Everything else follows `SameBoy`
//! (`sm83_cpu.c:409–452`, `timing.c:472–520`) and is single-source (SameBoy):
//!
//! - Normal to double speed: the M-cycle length changes from 16 ticks to 8 after 6
//!   CPU clock ticks. Double to normal: at once. The board changes the CPU, timer,
//!   serial and OAM-DMA rates; the PPU, HDMA and APU stay on the crystal clock \[3].
//! - DIV is reset by STOP (§8).
//! - With `P = 0` the CPU then pauses for **131,080 CPU clock ticks** (0x20008) counted
//!   at the speed in force while it counts (about 32,770 M-cycles from normal speed)
//!   and then resumes after the second byte. With `P = 1` there is no pause.
//! - A switch from double to single speed with the LCD on is simplified in `SameBoy` (it
//!   forces the "even" PPU alignment and says so).
//!
//! Other references disagree on the length of the pause (Pan Docs: 2,050 M-cycles; Mesen2:
//! about 33,942 M-cycles, tuned to a test ROM by its author; ares and mGBA switch at once).
//! No hardware-backed witness of the pause was found in Mooneye or `SameSuite`. U-2001.
//!
//! ## 10. OAM corruption: bus events the CPU emits
//!
//! The DMG-family PPU corrupts OAM when the CPU drives an address in `$FE00–$FEFF`
//! while the PPU is scanning OAM (mode 2). The CPU never touches OAM itself:
//! the board gives the PPU spec (R-PPU) a **bus event** for every M-cycle and the PPU
//! decides. An event is `(kind, address, idu)` with `kind` one of `read`, `write`,
//! `none` and `idu` the pre-operation address plus the operation (`+1`, `-1` or
//! pass-through) when the incrementer-decrementer is driving the address bus in that
//! cycle, whether or not a memory access happens. `SameBoy`'s behaviour, the contract:
//!
//! ```text
//! Cycle (row, per §1)                        addr on bus    kind   IDU     SameBoy raises
//! INC rr / DEC rr, row 1                     rr, pre-op     none   rr+/-1  write-type
//! LD SP,HL, row 1                            HL             none   SP=HL   write-type
//! PUSH rr, row 1                             SP, pre-op     none   SP-1    write-type
//! CALL nn / CALL cc taken, row 3; RST, row 1 SP, pre-op     none   SP-1    write-type
//! interrupt dispatch D1                      PC+1           none   PC-1    write-type (PC)
//! interrupt dispatch D1 (D2 in \[5])         SP, pre-op     none   SP-1    write-type (SP)
//! JR e / JR cc taken, row 2                  PC* (U-2003)   none   PC+e    write-type
//! any R or F or W row with addr in window    the address    r/w    (any)   read-type or write-type by kind
//! ```
//!
//! IDU activity that `SameBoy` **does not** turn into an extra event: the `+1`/`-1` of
//! `LD A,(HL+)`, `LD (HL+),A`, `POP`, `RET` and `RETI` rows, the `SP-1` of the two push
//! writes, and the `PC+1` of an opcode fetch from OAM. Pan Docs \[3] says some of
//! these cause a second corruption in the same cycle (a combined read-and-write
//! corruption pattern for increments on a read, one extra event for each `POP` and
//! the instruction fetch from OAM). Those cases are **not** in the contract
//! (`SameBoy` is the contract; U-2003) but the event shape above carries `idu` so the
//! PPU spec can adopt them without changing the CPU.
//!
//! Rules the event stream must respect:
//!
//! - A cycle that drives no address (`ADD HL,rr`, `ADD SP,e`, `LD HL,SP+e`, the
//!   internal cycles of `JP`, `RET`, `RET cc`) carries `idu = none` and no event
//!   (`SameBoy`; gb-ctr shows the bus at $0000 for them \[4]). consensus \[1]\[4].
//! - Only the window `$FE00–$FEFF` matters and only the DMG-family models consume
//!   events (§3 item 2). `SameBoy` ignores events on CGB and AGB.
//! - Where in the M-cycle the PPU row is read (`SameBoy` marks the T-cycle placement of
//!   most events as untested) is U-2003 together with the exact row-offset patterns,
//!   which belong to R-PPU.
//! - Hardware witnesses: Blargg `oam_bug` (`2-causes`, `3-non_causes`,
//!   `8-instr_effect`) \[11], whose readme says it verifies the bug on DMG. It lists
//!   `INC rp`, `DEC rp`, `LD A,(HL+)`, `LD A,(HL-)`, `POP rp` (counted as two
//!   increments) and `PUSH rp` (two increments) as causes, and `LD HL,SP+n`,
//!   `ADD HL,rp`, `ADD SP,n` as non-causes. The non-causes match the "no event"
//!   rows above. single-source (test author, DMG).
//!
//! ## 11. How the core exposes bus cycles to the board
//!
//! ADR-0004 \[15] applies. The core is a table-driven micro-op machine (§2 and §5.1 of the
//! ADR): the micro-op is one **M-cycle**; an action computes and returns a condition, the
//! engine runs the request, the in-cycle sample and the commit in the fixed order of ADR-0004
//! §2.2, and one sample is taken once. The shape below follows the 6502 board contract
//! (`crates/top-6502/src/lib.rs` §2 \[15]) where the board places strobes and the core never counts time.
//!
//! ```text
//! Proposal (built from latches; reissued with the same seq on resume)
//!   seq     u32 identity
//!   kind    Fetch | Read | Write | Internal
//!   addr    u16 value on A15..A0 during the cycle
//!   driven  Internal only: true when an address is driven (rows `I[x]` in §1)
//!   idu     none | inc | dec | pass   operation of the IDU on addr in this cycle (§10)
//!   data    u8, Write only
//!   role    Opcode | Operand | Data | Stack | Dispatch | Dummy (read whose data is discarded)
//!
//! Board completion
//!   data    u8 for Fetch/Read; the value actually on the bus (open-bus rules are the board's)
//!   cost    ticks of this cycle (16 normal speed, 8 double speed, longer when held)
//!   phase   the board places the read sample and the write effect inside the cycle. The core
//!           assumes only 0 <= e < cost. Per-register early or late classes belong to R-SYS/R-PPU
//!           (SameBoy keeps the table in the CPU file, `sm83_cpu.c:31–318`, U-2007)
//! ```
//!
//! - **Sample set.** Once per M-cycle the core reads `irq = IE & IF & $1F` (board
//!   output) at the cycle end. In a halted state it samples once per halted cycle, at
//!   the start of the cycle on CGB-family models and 2 T-cycles into it on DMG-family
//!   models (§7). At an instruction boundary the
//!   last sample decides dispatch (§6). During D3 and D4 it reads `IE` and `IF` again as
//!   §6 says. At the second STOP cycle it reads `W`, `K` and `P` (§8). One level read
//!   per edge, as ADR-0004 §2.3.
//! - **Core outputs besides the proposal:** `ack(bit)` at the end of D4 (the board clears
//!   that IF bit and returns the bit that was cleared; it is not the core's register);
//!   `div_reset`, `stop_enter`, `stop_leave`, `speed_toggle` at STOP; a **dormant state**
//!   (`Halted`, `Stopped`, `Locked`) so the scheduler can skip ahead (ADR-0002 §5.1).
//!   A dormant core wakes by a board sample, never by its own clock. `Locked` wakes only by reset.
//! - **Holds.** The board may withhold a grant before the access takes effect (CGB
//!   general-purpose and H-blank DMA hold the CPU, the speed-switch pause is a hold
//!   or a halted state). While held, the core keeps its proposal identity and phase. OAM-DMA
//!   bus conflicts are not holds: the board substitutes the read data.
//! - **State.** Scalars: `A F B C D E H L SP PC`, IME, armed-EI bit, `halt_skip` bit,
//!   halted, stopped, locked, `IR`, and the continuation. Savestate identity is append-only
//!   (AGENTS.md). Registers, flags and `IR` are the instruction's visible results. No
//!   counter of the speed-switch pause lives in the core; the board owns it.
//! - **Determinism.** Nothing in the core reads wall-clock time, randomness or host threads.
//!   Time is only what the board returns as `cost`.
//! - **Tables.** One description per form (the table in §1 is its machine-readable
//!   extract: one row per form, tokens `F R W I`, flags column), generated and checked
//!   per ADR-0004 §5 and `tools/tablegen`. Actions/conditions belong in
//!   `actions.lock`/`continuations.lock`. The 11 illegal opcodes get one `Lock` form.
//!   The interrupt dispatch, HALT, STOP and the CB prefix are forms of their own.
//!
//! ## 12. Reset and power-on
//!
//! The core resets with `IME = 0`, no armed `EI`, not halted, stopped or locked and
//! with a `NOP` in `IR`, so the first M-cycle fetches `PC` (die analysis \[5]). The
//! register values handed over by the boot ROM are model-specific and are part of
//! R-BOOT's contract, not this one. The core exposes a "load registers" entry for
//! them. What the CPU does in the first M-cycles after reset on each model is U-2009.
//!
//! ## 13. Test vectors, their limits and the hardware witnesses
//!
//! ### 13.1 The `SingleStepTests/sm83` corpus \[2]
//!
//! The corpus is `SingleStepTests/sm83` at commit
//! `f9c30210245dd691661db39f5ace022c465ecc2f`, directory `v1` (git tree
//! `96b36b943aa941a637b066a0ebe1fc031a39a12d`), MIT, `README.MD` SHA-1
//! `c5f7bf4355a1ec5dad7a77969627a210757f18be`. It has 500 files: 244 unprefixed
//! opcodes (every legal byte except `CB`) and 256 files `cb 00.json` to `cb ff.json`
//! (the name has a space), 1,000 vectors each, 500,000 in all. Per vector:
//! `initial` and `final` (`pc sp a b c d e f h l ime`, a `ram` list of `[address,
//! byte]`, and `ie` in `initial`), and `cycles`, a list of `[address, data, kind]`
//! with kind `r-m`, `-wm` or `---` per M-cycle. The README calls the set a translation
//! of ares' core, "probably not perfect". \[2]\[6]
//!
//! Observed format facts (inspected on the pinned commit, not stated in the README):
//!
//! - The first `cycles` row is the opcode fetch of the tested instruction, so a
//!   one-cycle instruction has one row (the README example shows a different shape;
//!   upstream issue #3 reports the confusion).
//! - `final.ei` exists only in `fb.json` (always 1; the README text and the files
//!   disagree on `ie` against `ei`, upstream issues #1 and #4). `FB` leaves `ime` as it was. `D9` sets `ime`; `F3` clears it.
//! - `initial.ie` is a random 0/1 with no effect on any outcome checked (files 00, 04,
//!   10, 76, C3, C9, D9, F3, FB). Initial `ime` does not trigger a dispatch in any vector.
//! - Memory is flat 64 KiB: every address is plain RAM. 67,777 vectors touch
//!   `$E000–$FDFF`, 1,445 touch `$FE00–$FE9F`, 852 touch `$FEA0–$FEFF`, 3,196 touch
//!   `$FF00–$FF7F`, and 33 touch `$FFFF`. 27,500 write `$0000–$7FFF`. This is
//!   by design (README; upstream issues #2 and #6 are about it).
//!
//! ### 13.2 What the vectors cannot qualify
//!
//! - Interrupt dispatch (§6): no vector starts with a pending request.
//! - HALT and STOP semantics (§7, §8) and the speed switch (§9).
//! - Timer, DMA and PPU races, strobe phase inside an M-cycle (§11, U-2007), any
//!   register side effect, the board map, CGB features.
//! - OAM corruption (§10) and the address of internal rows.
//! - Cycle phase: the corpus samples between M-cycles.
//!
//! ### 13.3 Vectors the `SameBoy` contract considers wrong
//!
//! Found by reading the contract against the vector shapes. `SameBoy` was **not** run on the
//! corpus, so the I-GB-CPU1 gate may add selectors; each addition must cite a reason.
//!
//! ```text
//! selector         vectors  why
//! 10.json          1000     STOP is a one-byte instruction of 3 M-cycles in the corpus. The contract
//!                           is a two-byte instruction whose length and effect depend on W, K, P (§8).
//! 76.json          1000     HALT is F + two internal rows with PC + 1. The contract has a dummy
//!                           fetch and a dormant state, or the HALT bug (§7).
//! idle-address     see      Every `---` row repeats the last driven address. For INC/DEC rr
//!                  below    (03 0B 13 1B 23 2B 33 3B), LD SP,HL (F9), PUSH (C5 D5 E5 F5),
//!                           RST (C7 CF D7 DF E7 EF F7 FF), CD, taken CALL cc (C4 CC D4 DC),
//!                           JR e and taken JR cc (18 20 28 30 38) the contract drives rr, HL,
//!                           SP or PC (§10). The rig compares only the kind and the count of
//!                           `---` rows and relies on the §10 bus-event tests for the address.
//! ```
//!
//! Everything else, including DAA, `ADD SP,e`, `LD HL,SP+e`, POP AF masking and every
//! M-cycle count and address of memory rows, agrees with the contract (checked for all
//! 500 files; the single apparent mismatch, `SBC A,A` leaving C equal to its input, is
//! the identity noted in §2). The 11 illegal bytes and `CB` itself have no file.
//!
//! ### 13.4 Harness contract
//!
//! Harness belongs in `crates/top-vectors` (serde and JSON are not allowed in the chip
//! crate). Pin `corpus/singlestep/sm83.sha256` (`# Source`, `# Commit`, `# Licence MIT`,
//! SHA-256 of each `v1` file, two spaces, relative path). Create
//! `corpus/singlestep/sm83.exceptions.tsv` with the three rows of §13.3. Run each
//! vector straight, split at every stop point with save and restore, and under random
//! bounds (ADR-0004 §11 \[15]). Compare row count, kind, address and data of every
//! non-internal row, the kind of internal rows, final registers, `ime`, the `ei` state,
//! and every final RAM byte. Supply initial RAM as a sparse map, serve it as flat RAM
//! with no I/O side effects, and keep every interrupt line inactive.
//!
//! ### 13.5 Hardware-backed witnesses
//!
//! "Claimed" means the test's own header lists the models where the author reports it
//! passing on hardware. It is not a published run log, so the confidence is
//! single-source (test author) unless the table says otherwise (CLEAN-ROOM). ROMs are
//! fetched by hash at test time and never committed. Blargg ROMs at
//! `retrio/gb-test-roms` `c240dd7d` \[11], SHA-1:
//! `cpu_instrs/cpu_instrs.gb` `a979a7321b63b8e744d75d6aa7866b1e00d43da8`,
//! `instr_timing/instr_timing.gb` `f740e20f3b916448395c795c8fdc0cc1848e7436`,
//! `mem_timing/mem_timing.gb` `ce3b2019a07bac448445f8fcf05e331150070908`,
//! `mem_timing-2/mem_timing.gb` `1f610b59a6258dfaab20fe66848b037cc9b0e94f`,
//! `halt_bug.gb` `00943776711ba2bb7f11683cf2446b026709b115`,
//! `interrupt_time/interrupt_time.gb` `bb081fc1448262eecda3a965d899361fcf984fad`,
//! `oam_bug/oam_bug.gb` `3d993cccadba1838283cefab671ba17fb7bf5f5a`. Mooneye \[10] and
//! `SameSuite` \[12] are built from the pinned source with the toolchain in their
//! READMEs; their built hashes go to the R-SYS test catalogue.
//!
//! ```text
//! Covers                        Witness (all paths in the pinned repositories)
//! ISA, flags, DAA               cpu_instrs (11 subtests); Mooneye acceptance/instr/daa, bits/reg_f
//! instruction cycle counts      instr_timing; Mooneye add_sp_e_timing, ld_hl_sp_e_timing, jp_timing,
//!                               jp_cc_timing, call_timing(2), call_cc_timing(2), ret_timing,
//!                               ret_cc_timing, push_timing, pop_timing, rst_timing
//! cycle in which memory is hit  mem_timing and mem_timing-2 (read, write, modify)
//! EI, DI, RETI                  Mooneye ei_timing, ei_sequence, rapid_di_ei, di_timing-GS,
//!                               reti_timing, reti_intr_timing
//! dispatch, cancel by IE        Mooneye intr_timing, interrupts/ie_push, if_ie_registers;
//!                               Blargg interrupt_time, cpu_instrs/02-interrupts
//! HALT                          Blargg halt_bug; Mooneye halt_ime0_ei, halt_ime0_nointr_timing,
//!                               halt_ime1_timing, halt_ime1_timing2-GS; SameSuite
//!                               interrupt/ei_delay_halt; nitro2k01 double-halt-cancel \[13]
//! OAM corruption (DMG)          Blargg oam_bug (1-lcd_sync .. 8-instr_effect)
//! timer and DIV phase           Mooneye div_timing, timer/*
//! OAM DMA from the CPU side     Mooneye oam_dma/basic, reg_read, sources-GS, oam_dma_start,
//!                               oam_dma_restart, oam_dma_timing
//! write strobe phase vs PPU     mealybug-tearoom-tests \[14] (DMG, CPU CGB C and D screenshots)
//! STOP, speed switch            none found (gb-ctr marks HALT and STOP "TODO" \[4]; U-2000, U-2001)
//! ```
//!
//! ## 14. Where the references disagree
//!
//! ```text
//! Topic                      SameBoy (contract)            Others
//! HALT, pending, IME = 1     returns to HALT (rewind PC)   ares, Gambatte, mGBA, Mesen2: no rewind
//! HALT bug on CGB            exists on all models          Gambatte: DMG only
//! STOP                       2 byte, W/K/P table (§8)      ares/vectors: 1 byte, no conditions;
//!                                                          mGBA: speed toggle on K else frontend sleep
//! Speed switch pause         131,080 CPU ticks             Pan Docs 2,050 M-cycles; Mesen2 ~33,942;
//!                                                          ares, mGBA: none
//! Illegal opcode             lock, IE cleared (device)     Mesen2 same; mGBA spins with IME = 0
//! DI on CGB/AGB              immediate                     Mooneye `di_timing-GS` author: delayed
//! OAM bug scope              IDU-only cycles + accesses    Pan Docs: also (HL+/-), POP/RET, PC in OAM
//! JR internal cycle address  PC (JR e) / PC+e (JR cc)      gb-ctr: derived from PCH; vectors: last
//! Dispatch IE/IF re-read     IE after D3, IF after D4      ares, Mesen2: IE and IF both after D3
//! HALT wake sample phase     DMG +2 T vs CGB               ares: mid-cycle sample for all; Mesen2 as SameBoy
//! ```
//!
//! # Known unknowns
//!
//! - U-2000 — STOP with IME = 1 and joypad wake-up glitches, the second-byte read timing, PPU, APU, HDMA and OAM-DMA state while stopped and on wake. Use §8.
//! - U-2001 — CGB speed-switch pause length, transient, odd PPU and APU alignments, interrupts during the pause, double to normal speed. Use §9.
//! - U-2002 — Illegal-opcode lock-up: pins and bus activity while locked, whether IF and IE keep changing. Use §4 (no IE write).
//! - U-2003 — OAM-corruption bus events: the JR internal-cycle address, combined read and IDU events, fetch from OAM, the SP-side event of dispatch, phase inside the M-cycle, model coverage. Use §10.
//! - U-2004 — Interrupt sampling and dispatch phases: boundary sample instant, IE and IF re-read instants in D3 and D4, the instant the IF bit clears, requests raised inside the dispatch. Use §6.
//! - U-2005 — HALT: sample instant of the entry decision, DMG against CGB wake phase, the HALT bug on CGB. Use §7.
//! - U-2006 — DI delay on CGB and AGB and other EI/DI/RETI edge sequences. Use §5.
//! - U-2007 — Read-sample and write-strobe phase inside the M-cycle per register, model and speed. Use the board-placed phase of §11.
//! - U-2008 — CPU-side bus conflicts and holds: OAM DMA, HDMA and GDMA stall alignment against instruction fetch, HALT and STOP. Use the hold model of §11.
//! - U-2009 — CPU state in the first M-cycles after reset or power-on, per model. Use §12.
//!
//! # References
//!
//! 1. Lior Halphon, [SameBoy at ea667ad79aa2](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    the reference (plan D1). `Core/sm83_cpu.c:31–318` (access conflict classes), `85–111,326–334`
//!    (cycle helpers, OAM events), `346–453` (illegal opcode, STOP), `705–740` (DAA),
//!    `1032–1054` (HALT), `1249–1253,1345–1358` (RETI, DI, EI), `1606–1719`
//!    (boundary, halted, dispatch); `Core/memory.c:93–109,196–233,540–551,1365–1377`
//!    (OAM corruption); `Core/timing.c:472–520` (speed switch).
//! 2. [SingleStepTests/sm83 at f9c30210245d](https://github.com/SingleStepTests/sm83/tree/f9c30210245dd691661db39f5ace022c465ecc2f),
//!    MIT, `README.MD`, `v1/*.json` (tree `96b36b943aa9`). Open upstream issues #1–#6.
//! 3. gbdev, [Pan Docs at 728441ad545534989550d3f6c39782af43800b3b](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/OAM_Corruption_Bug.md`, `halt.md`, `Interrupts.md`, `Reducing_Power_Consumption.md`
//!    (STOP), `CGB_Registers.md` (KEY1), `Timer_and_Divider_Registers.md`.
//! 4. Joonas Javanainen, [Game Boy: Complete Technical Reference at 8a7a0128e6cf](https://github.com/Gekkio/gb-ctr/tree/8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21),
//!    `chapter/cpu/timing.typ` (fetch/execute overlap), `chapter/cpu/instruction-set.typ`
//!    (per-instruction address and IDU tables; HALT and STOP are marked "TODO").
//! 5. `SonoSooS`, [SM83 internals note (gist), revision 8efa6645473411e78dd917169141c16c0d306ce1](https://gist.github.com/SonoSooS/c0055300670d678b5ae8433e20bea595),
//!    written from the decapped decode ROM of the emu-russia and Gekkio die work.
//!    A secondary write-up of die analysis; claims are single-source unless a
//!    second source is named.
//! 6. ares authors, [ares at 99a40a48677075c4b6b120ef69c656fe48fbed98](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98),
//!    `ares/component/processor/sm83/instructions.cpp:96–111,127–139,306–311,429–433`,
//!    `ares/gb/cpu/cpu.cpp:62–125`, `ares/gb/cpu/memory.cpp:1–59`. The generator of \[2].
//! 7. mGBA authors, [mGBA at 568c431e0dbd](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/sm83/sm83.c:90–199`, `src/sm83/isa-sm83.c:157–162,762–803`, `src/gb/gb.c:965–1131`.
//! 8. Gambatte authors, mirrored in [gambatte-libretro at c29be25df4e6](https://github.com/libretro/gambatte-libretro/tree/c29be25df4e65241cb91830f138e2ef93a4cbdbd)
//!    (upstream `sinamas/gambatte` is private), `libgambatte/src/cpu.cpp:498–520,596–612,1005–1031`.
//! 9. [Mesen2 at b9fa69ddc6d0](https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2),
//!    `Core/Gameboy/GbCpu.cpp:35–190,448–466,850–897`.
//! 10. Joonas Javanainen, [Mooneye Test Suite at 31510e12eea6](https://github.com/Gekkio/mooneye-test-suite/tree/31510e12eea6286d36eea060a6adde755e1067aa),
//!     `acceptance/` as listed in §13.5. The "Verified results" lines in each test header are the author's hardware claims.
//! 11. Shay Green (Blargg), [`gb-test-roms` mirror at c240dd7d700e](https://github.com/retrio/gb-test-roms/tree/c240dd7d700e5c0b00a7bbba52b53e4ee67b5f15),
//!     SHA-1 digests in §13.5, `oam_bug/readme.txt`.
//! 12. Lior Halphon, [SameSuite at f15645fb49a4](https://github.com/LIJI32/SameSuite/tree/f15645fb049a47ea235f6d2c9a033e72d8087901),
//!     `interrupt/ei_delay_halt.asm`.
//! 13. nitro2k01, [little-things-gb at ce015ca2949b](https://github.com/nitro2k01/little-things-gb/tree/ce015ca2949b4db2babd03fe387b8b1999a8f60a),
//!     `double-halt-cancel/README.md` and its DMG and CGB captures.
//! 14. Matt Currie, [mealybug-tearoom-tests at 70e88fb90b59](https://github.com/mattcurrie/mealybug-tearoom-tests/tree/70e88fb90b59d19dfbb9c3ac36c64105202bb1f4),
//!     `README.md`, `expected/` (DMG and CPU CGB C and D screenshots).
//! 15. Tower of Power, ADR-0004 (§2, §4, §5, §11), ADR-0002 (§5.1), the 6502 header
//!     (`crates/top-6502/src/lib.rs` §2, §11), `docs/process/CLEAN-ROOM.md`, the M-GB plan
//!     (decisions D1, D2, D16, I-GB-CPU1) and issue #753.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod alu;
mod bus;
mod cpu;
mod table;

#[cfg(test)]
mod tests;

pub use bus::{
    BusEvent, Completion, CycleError, Dormant, Effect, Idu, Inputs, Kind, Proposal, Role, Timing,
};
pub use cpu::{FastCycle, Model, Registers, Sm83, Snapshot};

mod exec;
