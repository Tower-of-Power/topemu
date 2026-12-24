// SPDX-License-Identifier: MPL-2.0
//! NEC V810 (`µPD70732`) 32-bit RISC CPU.
//!
//! # Used in
//!
//! - NEC PC-FX and PC-FXGA, profile [`PcFx`]. The text below describes it.
//! - Nintendo Virtual Boy, profile [`Nvc`]. "Profiles" lists its differences.
//!
//! The board supplies wiring, bus widths and waits.
//!
//! # Overview
//!
//! Thirty-two 32-bit general registers, 16- and 32-bit instructions, separate
//! 32-bit byte-addressed memory and I/O spaces, a 1 KiB instruction cache,
//! integer and single-precision operations, and interruptible bit strings.
//! Memory, I/O data, and instruction halfwords are little-endian. Arithmetic on
//! addresses and the PC wraps at 32 bits. The CPU runs at approximately
//! 21.4772727 MHz on PC-FX \[3]\[4]\[5].
//!
//! Evidence labels apply to the claims in their paragraph or table. NEC defines
//! the architecture. Mednafen 1.32.1 PC-FX accurate mode supplies the
//! deterministic reference timing and fills observable gaps. The few places
//! where the reference differs from NEC are called out with the selected
//! behavior and a hardware question. `PCFXemu` inherits the Mednafen CPU, so its
//! implementation is one lineage. A console measurement establishes the result
//! of the named probe; a fitted constant, inferred mechanism, or emulator trace
//! by itself remains single-source.
//!
//! # Register / port map
//!
//! General registers \[1] (official): r0 reads zero and discards writes; r1–r31
//! are general storage. r26–r30 are implicit string operands (see §6); r30 is
//! also the high product, remainder, or CAXI replacement; r31 is the JAL link.
//! PC bit 0 is zero. Reads use the inputs at instruction start even when source,
//! destination, and implicit register indices alias.
//!
//! System registers use a five-bit ID, written by LDSR and read by STSR.
//! Masks and architecturally defined reset values are official \[1]. Other
//! reset values and reserved read/write behavior are the reference \[4].
//!
//! | ID | Name | Read and write semantics | Reset |
//! |---:|---|---|---:|
//! | 0 | EIPC | Saved PC for regular entry, writable, bit 0 zero | 0 (undefined in NEC) |
//! | 1 | EIPSW | Saved PSW for regular entry, writable with PSW mask | 0 (undefined in NEC) |
//! | 2 | FEPC | Saved PC for NMI or duplexed entry, writable, bit 0 zero | 0 (undefined in NEC) |
//! | 3 | FEPSW | Saved PSW for NMI or duplexed entry, writable with PSW mask | 0 (undefined in NEC) |
//! | 4 | ECR | Read-only. FECC is bits 31:16, EICC bits 15:0 | `0x0000_fff0` |
//! | 5 | PSW | Writable mask `0x000f_f3ff`; reserved bits read zero | `0x0000_8000` |
//! | 6 | PIR | Read-only family ID; low nibble NEC-reserved | `0x0000_8100` |
//! | 7 | TKCW | Read-only fixed floating-point control | `0x0000_00e0` |
//! | 8–23 | Reserved | Read zero, writes ignored | 0 |
//! | 24 | CHCW | Read ICE only, writes control cache (see §5) | 0 |
//! | 25 | ADTRE | Writable instruction address for AE, bit 0 zero | 0 |
//! | 26–29, 31 | Reserved | Read zero, writes ignored | 0 |
//! | 30 | Reserved | Read 6 (retail observation), writes ignored | 6 |
//!
//! PSW bits: 19:16 interrupt threshold I, 15 NP (NMI/duplexed level),
//! 14 EP (normal exception or interrupt level), 13 AE (address trap enable),
//! 12 ID (maskable interrupt disable); 9 FRO, 8 FIV, 7 FZD, 6 FOV, 5 FUD,
//! 4 FPR (sticky floating-point status); 3 CY, 2 OV, 1 S, 0 Z. TKCW encodes
//! traps enabled for invalid, zero divide and overflow, disabled for underflow
//! and precision. Default rounding is nearest. PSW writes and RETI replace
//! the status, including sticky flags, and immediately affect IRQ eligibility.
//! Reset starts at `0xffff_fff0`, invalidates every cache sub-block, clears
//! both halt states and all partial instruction state. Initialize r1–r31 to
//! zero for the reference profile; NEC leaves them undefined. The board owns
//! the live IRQ input, and reset must discard any older CPU-side acceptance.
//! The reserved ID 30 read is from `FE_game` hwtest4 page 8(a), which reported
//! zero for the other reserved IDs. Mednafen returns zero for every reserved
//! ID. Keep 6 for the retail profile; write behavior and stepping variation
//! are open (U-1710, hw-measured read \[10]).
//!
//! # Behaviour and quirks
//!
//! ## 1. Decode and operands
//!
//! Let `a` be the halfword fetched at the instruction PC, `b` the halfword
//! fetched at PC+2 only for a long instruction. In the table, `p = a[15:10]`,
//! `x = a[4:0]` and `y = a[9:5]`. Interpret x/y as r1/r2 operands where
//! applicable (they index arbitrary registers, including r0). `sxN` sign
//! extends an N-bit quantity; unsigned immediates are zero extended.
//!
//! | Format | Bytes | Fields after primary decode |
//! |---|---:|---|
//! | I | 2 | x = source register, y = second/destination register |
//! | II | 2 | x = imm5, system ID, trap vector or bit-string subcode; y = register where used |
//! | III | 2 | `a[15:13] = 100₂`, condition `a[12:9]`, displacement `sx9(a & 0x1fe)` |
//! | IV | 4 | displacement `sx26(((a & 0x3ff) << 16) + (b & 0xfffe))` |
//! | V | 4 | x = source register, y = destination register, b = imm16 |
//! | VI | 4 | x = address base register, y = data register, b = signed disp16 |
//! | VII | 4 | x = source register, y = second/destination register, subcode `b[15:10]`; `b[9:0]` RFU |
//!
//! PC normally advances by the byte length. Branches add displacement to the
//! instruction's own PC. JMP uses `r[x] & !1`. JAL writes r31 = PC+4.
//! Displacement ranges are −256 through +254 (III) and −33,554,432 through
//! +33,554,430 (IV), both in steps of two.
//! There is no architectural delay slot. A numeric range in the primary table
//! denotes consecutive primary values in mnemonic order, except the unified
//! branch range which decodes by condition. Decode is official \[1]; ignored
//! operand bits and invalid charges include reference behavior \[4].
//!
//! | p (hex) | Format | Instruction | Internal clocks | Flag group |
//! |---|---|---|---|---|
//! | 00 | I | MOV | 1 | — |
//! | 01–03 | I | ADD, SUB, CMP | 1 | add, sub, sub |
//! | 04–05 | I | SHL, SHR | 1 | shift |
//! | 06 | I | JMP | 3 + §4 | — |
//! | 07 | I | SAR | 1 | shift |
//! | 08–0b | I | MUL, DIV, MULU, DIVU | 13, 38, 13, 36 | mul/div |
//! | 0c–0f | I | OR, AND, XOR, NOT | 1 | logic |
//! | 10–13 | II | MOV, ADD, SETF, CMP | 1 | —, add, —, sub |
//! | 14–15 | II | SHL, SHR | 1 | shift |
//! | 16 | II | Illegal | 1 | exception |
//! | 17 | II | SAR | 1 | shift |
//! | 18–1a | II | TRAP, RETI, HALT | 15, 10, 1 | §3 |
//! | 1b | II | Illegal | 1 | exception |
//! | 1c–1d | II | LDSR, STSR | 1 + maintenance if any, 1 | PSW only via LDSR to ID 5 |
//! | 1e | II | Illegal | 1 | exception |
//! | 1f | II | Bit string | §6 | §6 |
//! | 20–27 | III | Bcond | 1 fallthrough, 3 taken + §4 | — |
//! | 28–29 | V | MOVEA, ADDI | 1 | —, add |
//! | 2a–2b | IV | JR, JAL | 3 + §4 | — |
//! | 2c–2f | V | ORI, ANDI, XORI, MOVHI | 1 | logic, logic, logic, — |
//! | 30–31 | VI | LD.B, LD.H | §4 | — |
//! | 32 | reserved | Illegal, two-byte fetch | 1 | exception |
//! | 33–35 | VI | LD.W, ST.B, ST.H | §4 | — |
//! | 36 | reserved | Illegal, two-byte fetch | 1 | exception |
//! | 37 | VI | ST.W | §4 | — |
//! | 38–39 | VI | IN.B, IN.H | 3 | — |
//! | 3a | VI | CAXI | 26 in reference; NEC 22/26 for 32/16-bit bus | sub |
//! | 3b | VI | IN.W | 3/5 for 32/16-bit I/O | — |
//! | 3c–3d | VI | OUT.B, OUT.H | §4 | — |
//! | 3e | VII | Floating-point group | §7 | §7 |
//! | 3f | VI | OUT.W | §4 | — |
//!
//! For JMP ignore y; for RETI/HALT ignore both; for TRAP and BSTR ignore y;
//! SETF uses `x & 15`. FPP ignores its low ten extension bits and traps if
//! the six-bit subcode is unassigned. A long illegal FPP still fetches b.
//! Displacement bit 0 is masked; neither odd offsets nor nonzero unused
//! operand bits generate an alignment fault in the reference. Opcodes 16
//! and 1e, and FPP subcodes 08, 09, 0a and 0c, are illegal on the PC-FX and
//! defined on the Virtual Boy (see "Profiles").
//!
//! | Condition (hex) | Branch | Predicate (bit flags) |
//! |---:|---|---|
//! | 0 | BV | OV |
//! | 1 | BC/BL | CY |
//! | 2 | BZ/BE | Z |
//! | 3 | BNH | CY or Z |
//! | 4 | BN | S |
//! | 5 | BR | true |
//! | 6 | BLT | S xor OV |
//! | 7 | BLE | (S xor OV) or Z |
//! | 8 | BNV | !OV |
//! | 9 | BNC/BNL | !CY |
//! | a | BNZ/BNE | !Z |
//! | b | BH | !(CY or Z) |
//! | c | BP | !S |
//! | d | NOP | false |
//! | e | BGE | !(S xor OV) |
//! | f | BGT | !((S xor OV) or Z) |
//!
//! SETF writes the same predicate as 0 or 1. It leaves all flags unchanged.
//! The Bcond encoding with condition d falls through for every displacement.
//!
//! ## 2. Integer and bus effects
//!
//! Official \[1] with reference alias handling \[4]. For register arithmetic,
//! let A be old r[y], B old r[x]. MOV and NOT use B only. Immediate MOV, ADD
//! and CMP substitute sx5(x) for B. MOVEA and ADDI compute r[x]+sx16(b),
//! MOVHI computes r[x]+(b<<16), and ORI/ANDI/XORI combine r[x] with unsigned
//! b. Results go to r[y] except CMP, which updates flags without a write.
//!
//! - **Add**: CY is unsigned carry out, OV is signed overflow (same input
//!   signs and a changed result sign), S is result bit 31 and Z tests zero.
//! - **Sub**: compute A−B. CY is unsigned borrow (A<B), OV is signed overflow
//!   (different input signs and the result sign differs from A), S/Z come
//!   from the result.
//! - **Shift**: SHL and SHR zero-fill, SAR repeats the old sign bit. Count is
//!   B modulo 32, or x for immediate. CY is the last outgoing bit (old bit
//!   `32-count` for left or `count-1` for right); CY=0 for count zero. OV=0,
//!   with S/Z from the result, including a zero-count shift.
//! - **Logic**: OV=0, S/Z from the result, CY unchanged. ANDI's result has
//!   S=0 because its upper 16 bits are zero.
//! - **MUL/MULU**: multiply A by B as signed/unsigned to 64 bits. Write high
//!   32 bits to r30 first and then low bits to r[y]. S/Z test the low word,
//!   OV means the full product cannot be represented in the corresponding
//!   signed/unsigned 32-bit type, and CY is unchanged.
//! - **DIV/DIVU**: divide A by B as signed/unsigned, quotient toward zero
//!   and remainder with dividend's sign for DIV. Write remainder to r30,
//!   then quotient to r[y]; S/Z test the quotient and CY is unchanged.
//!   OV=0 except signed `0x80000000 / 0xffffffff`, which writes quotient
//!   `0x80000000`, remainder 0 and OV=1. Zero divisor instead traps with both
//!   destinations and all arithmetic flags preserved, at the instruction's
//!   own PC. The reference charges full 38/36 clocks even on divide by zero.
//!
//! Calculate the result flags even if r[y] is r0. Mednafen's temporary result
//! survives until the next decode clears r0; model this observably with a
//! result value and a discarded r0 write.
//!
//! For LD/ST/IN/OUT/CAXI, compute `EA = r[x] + sx16(b)`, then clear zero,
//! one, or two low bits for byte, halfword, or word respectively. LD reads
//! memory (sign extends byte/halfword); IN reads I/O (zero extends). ST
//! writes memory, OUT writes I/O, each using the width-selected low bits of
//! r[y]. A word transfer on a 16-bit bus has low then high halfword beats at
//! EA and EA+2. The board selects read and write width independently; use
//! separate bus operation kinds for code fetch, data and I/O. In the reference
//! profile memory defaults to 16 bits, with top address byte 00 using both
//! directions at 32 bits, a0–af using 16-bit reads/32-bit writes, and b0–bf
//! using 32-bit reads/16-bit writes. I/O words split into halfwords on PC-FX.
//! `FE_game` hwtest2 page 1 read all ones for IN.H at 0x0fc1 and IN.W at
//! 0x0fc2, while misaligned memory operations accessed the aligned location
//! without NMI (hw-measured \[10]). For the retail I/O profile, retain the
//! unmasked address to identify misaligned IN.H/IN.W. Return `0x0000_ffff`
//! or `0xffff_ffff` without a port callback in 3 internal clocks, following
//! `PCFXemu`'s interpretation. NEC and Mednafen mask the address for all IN
//! widths. Other ports and the exact bus strobe are U-1710.
//!
//! CAXI uses aligned memory, with an architectural bus lock from read
//! through write. Read word M, compute flags from old r[y]−M, then always
//! write a word to EA: old r30 on equality, M on inequality. Finally copy M
//! to r[y]. A failed compare still issues the write. Model the pair as one
//! interlocked CPU operation; the reference uses ordinary bus callbacks and
//! no extra lock signal. DMA-visible timing is open (U-1709).
//!
//! ## 3. Exceptions, IRQ, and HALT
//!
//! Official \[1]\[2] unless a reference or measurement is identified. Choose
//! Reset, then eligible NMI, then highest eligible INT, then address trap,
//! then the executing instruction's exception. TRAP, illegal instruction,
//! divide by zero and FPU exceptions are mutually exclusive instruction
//! outcomes. The board presents the highest asserted INT level or no request.
//! An INT at level n is eligible exactly when NP=EP=ID=0 and n≥I.
//!
//! | Cause | ECR code | Handler PC | Saved PC |
//! |---|---|---|---|
//! | Reset | fff0 (EICC) | `ffff_fff0` | undefined |
//! | NMI | ffd0 (FECC) | `ffff_ffd0` | next, or interrupted long instruction |
//! | INT n (0–15) | fe00 + 16n | `ffff_fe00` + 16n | next, or interrupted long instruction |
//! | Address trap | ffc0 | `ffff_ffc0` | instruction start |
//! | TRAP x (0–31) | ffa0 + x | `ffff_ffa0` + (x & 16) | instruction start + 2 |
//! | Illegal instruction or subcode | ff90 | `ffff_ff90` | instruction start |
//! | Integer divide by zero | ff80 | `ffff_ff80` | instruction start |
//! | FRO, FIV, FZD, FOV | ff60, ff70, ff68, ff64 | `ffff_ff60` | instruction start |
//! | Duplexed exception | triggering code (FECC) | `ffff_ffd0` | same restore PC as triggering cause |
//!
//! Entry saves the restore PC and the pre-entry PSW. IRQ and regular exception
//! save EIPC/EIPSW and EICC, set EP and ID, clear AE. INT additionally sets I
//! to min(n+1, 15). The code updates its half of ECR, preserving the other
//! half as NEC specifies; upstream Mednafen overwrites the full ECR on INT
//! (single-source \[4], U-1704). Reevaluate the live level when masking changes.
//! Exception at EP=1 and NP=0 instead saves FEPC/FEPSW and FECC, sets NP and
//! ID, clears AE, and vectors to the duplexed handler. NMI ignores ID/EP/I,
//! uses that same high bank with code ffd0, and preserves EP. An NMI edge
//! arriving with NP set is held as a single request and can be taken once NP
//! clears, subject to NEC's latch-clear window (U-1704).
//!
//! A synchronous exception with NP already set issues three sequential data
//! writes on the architecture: `0xffff_0000 + code` to 0, current PSW to 4
//! and restore PC to 8, then enters fatal HALT. Stock Mednafen enters that
//! halt without writes \[4]. Fatal HALT only exits on reset. Normal HALT
//! retires with PC+2, leaves flags intact, and stops issuing instructions
//! and fetches until accepted INT, NMI or reset. Masked requests leave it
//! halted; acceptance saves the post-HALT PC. Use the NEC halt boundary;
//! stock Mednafen can continue the dispatch loop until its next event,
//! corrected in `PCFXemu` \[4]\[10] (U-1704). RETI restores FEPC/FEPSW if the
//! current NP is set, otherwise EIPC/EIPSW. It restores the whole masked
//! PSW and the even PC and ends at an IRQ sampling boundary.
//!
//! Address trap compares the instruction start PC with ADTRE at an issue
//! boundary when AE is set, before that instruction performs any effects.
//! An extension address by itself never triggers a trap. The retail
//! `FE_game` hwtest4 page 1(a) measured FFC0, EIPC at the matching instruction,
//! saved AE=1 and handler AE=0 for both short and long instructions, and zero
//! traps for a matched extension address (hw-measured \[10]). Stock
//! Mednafen stores ADTRE but omits the trap. Use the official rule.
//!
//! Ordinary instructions and their bus beats finish before interrupt
//! acceptance. A hold or WAIT does not create another retirement or let an
//! interrupt cut a bus beat. NEC lists DIV, DIVU, all FPP and BSTR as
//! abortable: if IRQ/NMI is accepted before completion, save their start
//! PC. A DIV/FPP abort leaves its output and arithmetic/FP flags untouched;
//! restarts redo the operation with the then-current GPRs. BSTR saves
//! completed progress as in §6. Implement an interrupt sample after each
//! completed internal clock of DIV/FPP before their final commit; after
//! commit the restore PC is next. NEC documents the restart result, while
//! exact microprogram sample clocks and fault races are open (U-1705).
//! The accurate reference treats DIV/FPP atomically and sometimes fetches
//! the preempted opcode before vectoring; neither artifact is needed to
//! recognize instruction boundaries. Until entry timing can be isolated,
//! charge no separate internal clocks for exception/IRQ dispatch in the
//! reference timing model. Handler fetch/refill and external waits apply.
//!
//! ## 4. Internal clocks and observable hazards
//!
//! The V810 has a five-stage pipeline and interlocks register and flag
//! dependencies. NEC documents one-clock throughput for simple independent
//! instructions and lists minimum no-WAIT, no-hazard, cache-hit timings;
//! the five-stage description is corroborated by the PC-FX programming
//! notes \[1]\[2]\[3]\[5]. There is no guest-visible delayed load, delayed
//! flag write or branch slot. Use boundaries for fetch/extension, operand
//! capture, internal execution, bus transfer and retirement. These are
//! emulation phases; NEC does not specify their one-to-one assignment to
//! internal stages. The board charges external WAIT, bus ownership,
//! refresh and device arbitration at each bus access. A cache or CPU issue
//! charge already listed here is charged once. Output or commit happens at
//! the defined bus/retirement boundary; a stopped board does not repeat it.
//!
//! The Mednafen accurate charges in §§1–7 define reference comparisons.
//! In this model keep the immediately preceding instruction class: Load,
//! Store, Out, Long (MUL/MULU/DIV/DIVU or any FPP group), or Other. Initialize
//! to Other. INT entry clears it to Other; RETI and all other instructions
//! outside the four named classes set Other. The load rule uses producer
//! class only \[4] (single-source).
//!
//! | Instruction | Internal charge and bus issue point |
//! |---|---|
//! | LD.B, LD.H, LD.W on 32-bit bus | 1 after Long, 2 after Load, 3 otherwise; issue read after first clock |
//! | LD.W on 16-bit bus | 1 after Long, 4 after Load, 5 otherwise; issue ordered halves after first clock |
//! | ST.B, ST.H, ST.W on 32-bit bus | 1, plus 1 after any Store; issue write after first clock |
//! | ST.W on 16-bit bus | 1, plus 3 after any Store; issue ordered halves after first clock |
//! | IN.B, IN.H, IN.W on 32-bit I/O | 3, then issue read |
//! | IN.W on 16-bit I/O | 5, then issue ordered halves |
//! | OUT.B, OUT.H, OUT.W on 32-bit I/O | 1, plus 1 after any Out; issue write after first clock |
//! | OUT.W on 16-bit I/O | 1, plus 3 after any Out; issue ordered halves after first clock |
//! | CAXI | 26 before the read and then write, either width |
//!
//! There is no additional reference core clock between the two callbacks of
//! a regular split transfer; the board still schedules distinct ordered
//! physical beats. A load following a long instruction costs 1 regardless of
//! dependency in Mednafen; NEC's overlap clause requires independence. NEC's
//! load and store footnotes give isolated/paired costs and refer to repeat
//! stores of the same instruction. The measured mixed store-width pairing
//! also stalls (hwtest4 page 3). The reference adds no separate load-address
//! or flag availability delay. A taken JMP/JR/JAL/Bcond costs 3 and discards
//! sequential decode. It adds 1 if ICE is active and the target has bit 1
//! set, regardless of the target length. RETI's 10 includes the redirect and
//! takes no branch-alignment surcharge in the reference \[1]\[4]\[10].
//!
//! Retail observations and limits (U-1700, U-1701, U-1704, U-1705, U-1709):
//!
//! - **hw-measured, `FE_game` hwtest4 page 3.** Cached CMP; untaken BNE at
//!   3.9 clocks, CMP; NOP; BNE also 3.9, CMP; two NOPs; BNE also 3.9.
//!   CMP; STSR PSW at 3.1, CMP; SETF at 2.1, shift; BNE at 5.0 and
//!   CMPF.S; BNE at 15.0. ADD writing a load's base then LD.W at 7.1,
//!   dependent LD.W; LD.W at 8.3, dependent LD; ADD at 4.1 vs 3.9 control.
//!   **Single-source fit:** flags ready after writer end +2 (integer ALU),
//!   +3 (shift/multiply), +7 (CMPF.S), +0 (CAXI/LDSR). Bcond waits to
//!   that point, STSR PSW to one clock earlier, SETF has no flag wait. A load
//!   reading a recently written base waits to writer end +3, or +4 for a
//!   preceding load. `PCFXemu` tracks the last two GPR writers. The combined
//!   CMPF.S test cannot isolate its execution time from its flag delay
//!   \[6]\[10]\[11].
//! - **hw-measured**, DIAG12 K16: cached taken branch to a halfword-offset
//!   short instruction had no alignment surcharge, a halfword-offset long
//!   target added 1. In `FE_game` hwtest5 page 1(b), adding a taken branch
//!   directly after DIV added ~1 clock in the tested loop; its general
//!   prediction rule is a fitted model \[7]\[10].
//! - **hw-measured**, `FE_game` hwtest6 pages 2 and 10: RETI loop measured 22
//!   clocks vs 16 for a JMP control, implying RETI about 9 with the 3-clock
//!   JMP baseline. Positive/negative unit divisors took 12 clocks in DIV,
//!   other tested nonzero divisors 38.9, and DIVU took 37.0. A timer IRQ
//!   probe including handler work took 39.6 clocks warm / 436.4 cold / 72.7
//!   uncached. DIAG12 K19's different handler took 153 warm / 433 cold;
//!   neither row yields an isolated CPU acceptance constant \[7]\[10].
//! - **hw-measured**, `FE_game` lab and page 11 timed real console mixes of
//!   I/O, RAM, and timer operations. Page 11 shows a once-per-line hold
//!   even with KING fetch off, notably for RAM stores, uncached fetch and
//!   some reads. Treat these as board observations; the fitted queue depth,
//!   hold edge, or IRQ surcharge is not evidence of an internal CPU stage
//!   \[8]\[9]. The audit’s flag-stall citation describes a hypothesis;
//!   ktrace's phase offsets reproduce `PCFXemu` and are simulator output
//!   \[6]\[11].
//!
//! ## 5. Instruction cache and CHCW
//!
//! Official geometry \[1]: 128 direct-mapped entries with a shared 22-bit tag
//! and two separately valid four-byte data sub-blocks. For byte address A,
//! entry is A[9:3], tag A[31:10], sub-block A[2], and halfword select A[1].
//! A hit requires both tag equality and validity of that sub-block.
//! Replacing a tag invalidates both old words. The new sub-block becomes
//! valid only after all of its external beats complete. A same-tag fill
//! leaves the other sub-block intact. Each halfword fetch resolves its own
//! address; e.g. a long instruction at 0x02 crosses sub-blocks within an
//! entry and one at 0x06 crosses entries. A data write to code does not snoop
//! or invalidate I-cache. ICE=0 bypasses fetch lookup while keeping cache
//! contents. With the external enable active, ICE=1 enables lookup.
//!
//! As a single-source reference rule \[4], a miss fills the addressed
//! four-byte word only, aligned down to a word. Add 2 internal clocks on a
//! 32-bit fetch bus, or 3 on 16-bit, then issue one word or two low-to-high
//! halfwords. A hit adds 0. With cache off issue each instruction halfword
//! on a 16-bit fetch, adding 0 to a first halfword and 2 to its extension.
//! There is no reference speculative fetch. Once a granted second beat is
//! complete, a debugger stop or event must resume from the delivered data;
//! it cannot reread a volatile fetch address.
//!
//! CHCW has stable ICE in bit 1, one-shot ICC=0, ICD=4 and ICR=5 (bit
//! positions), and reserved bits 7:6 and 3:2. In an LDSR, write ICE from the
//! operand. Decode the command using `value & 0x31`: zero is none, 1 clear,
//! 0x10 dump, 0x20 restore. Other encodings update ICE only as the reference
//! choice; NEC does not guarantee simultaneous commands. STSR reads only
//! bit 1. NEC states the next instruction fetch is the activation point
//! after LDSR; reference lookup switches immediately at the next fetch of
//! any halfword. No hidden prefetch after this write in the baseline model.
//!
//! - **ICC**: CEN=value[31:20], CEC=value[19:8]. With CEN<128, clear
//!   min(CEC, 128) entries starting at CEN and wrapping from 127 to 0.
//!   Count zero or CEN out of range clears none (official bounds).
//!   Clear both valid bits and zero tag/payload storage for deterministic
//!   dumps. No extra baseline clocks. NEC and Mednafen truncate the span
//!   at entry 127. `FE_game` hwtest4 page 2 C5 found that CEN=126, CEC=4
//!   also invalidated entry 0 on the retail chip (hw-measured \[10]).
//!   The retail rule generalizes that wrap to valid starts; upper CEN bits,
//!   count extremes and raw payload are open (U-1702).
//! - **ICD/ICR**: SA=value & `0xffff_ff00`. Transfer 256 data words in
//!   ascending entry/sub-block order, at SA+8i and SA+8i+4 for entry i.
//!   Then transfer 128 tag words at SA+1024+4i. Tag word packs tag in bits
//!   21:0, sub-block 0 valid at 22 and sub-block 1 valid at 23. Dump zero in
//!   31:24; restore ignores those bits. NEC reserves 27:24. Transfer raw
//!   data even for invalid slots. Apply wrapping address arithmetic. The
//!   deterministic word/beat model is 2 clocks per bus beat before issue:
//!   768 clocks for 384 word beats on a 32-bit bus or 1536 for 768 halfword
//!   beats on a 16-bit bus, plus the LDSR clock and board waits. Mixed
//!   widths use each address's selected bus width. A stop in maintenance
//!   must resume the next unapplied beat and preserve a half-read word.
//!   NEC holds interrupts during maintenance and services an eligible held
//!   request after completion; an INT asserted while NP/EP/ID disallow
//!   it does not latch. Sample current or remembered eligible requests
//!   after completion, with reset highest priority. Transient INT retention
//!   is absent in the reference and the exact edge is open (U-1703).
//!
//! **hw-measured** (\[7]\[10]): DIAG12 K16 found 6.2 clocks per apparent
//! line using one word and 5.7 using both, ruling out twice the cost
//! for the second probe. Later `FE_game` hwtest5 page 1 software cache probes
//! saw words 0–3, 1–4, or 15–18 filled when entry targets were at offsets
//! 0, 4, or 60 respectively, even when execution skipped the trailing words.
//! `FE_game` hwtest6 page 5 found eight warmed words on a cold fetch from a
//! halfword-offset target. `PCFXemu`'s **single-source fit** queues four
//! words (eight in that case) from the addressed word, returning the first
//! after 11 clocks plus page cost, then one per clock on the RAM probe.
//! This is evidence for an implementation beyond the reference's sub-block
//! demand refill. Region-specific burst and cache-off timing remain open
//! (U-1701). Page 12 measurements of 1847.3/831.0 clocks for dump/restore
//! loops include loop/LDSR overhead. The 1840/824 estimates and the ICC
//! command-duration fit are not general per-beat silicon constants (U-1703).
//!
//! ## 6. Bit strings and restart
//!
//! Low five bits of the first halfword select the form. Unlisted selectors
//! trap illegal with the fault PC and one internal clock. The other five
//! operand bits have no effect. Operations visit bit 0 as the least significant
//! bit of a little-endian word. Addresses and the search skipped counter wrap
//! at 32 bits \[1]\[4] (official and single-source).
//!
//! | x (hex) | Mnemonic | Operation |
//! |---:|---|---|
//! | 00 | SCH0BSU | find 0, upward |
//! | 01 | SCH0BSD | find 0, downward |
//! | 02 | SCH1BSU | find 1, upward |
//! | 03 | SCH1BSD | find 1, downward |
//! | 08 | ORBSU | D or S |
//! | 09 | ANDBSU | D and S |
//! | 0a | XORBSU | D xor S |
//! | 0b | MOVBSU | S |
//! | 0c | ORNBSU | D or !S |
//! | 0d | ANDNBSU | D and !S |
//! | 0e | XORNBSU | D xor !S |
//! | 0f | NOTBSU | !S |
//!
//! **Common:** source word address r30 & !3, bit offset r27 & 31, unsigned
//! remaining length r28. For transfers, destination word address r29 & !3,
//! destination offset r26 & 31. For searches r29 is a 32-bit accumulator
//! of nonmatches and r26 is untouched. Model each pointer as an aligned
//! word plus an offset. An upward step from bit 31 moves to bit 0 at addr+4;
//! a downward step from bit 0 moves to bit 31 at addr−4. All other steps
//! change only the offset.
//!
//! **Search:** for each examined bit, step once in the direction of search
//! and subtract one from r28. If it matches, leave r29 unchanged for that
//! bit and finish with Z=0. Otherwise increment r29 and continue. If
//! exhausted, Z=1; an initially empty search sets Z=1 with no bus access or
//! cursor/count writes (official zero-length case). On a partial search
//! publish the cursor of the next unexamined bit, accumulated nonmatches,
//! and remaining count, leaving Z unchanged until the outcome. Other
//! flags are preserved. Sample a pending interrupt at a source-word
//! boundary after the step. The position after a match and decrement
//! counting the matching bit are **hw-measured** \[10], and take precedence
//! for retail PC-FX (U-1706). For a 1 at absolute bit 77, upward start at
//! word 0 bit 3, length 200, r29=0 yielded word 2 bit 14, length 125,
//! skipped 74. Downward start word 2 bit 20, length 80 yielded word 2
//! bit 12, length 72, skipped 7. NEC's search instruction text says one bit
//! before the hit; Mednafen uses the preceding position and leaves the hit
//! in the remaining count. Its down-search advances the word after its
//! updated offset reaches 0 instead of after examining bit 0. Keep those
//! reference divergences out of retail search expected values.
//!
//! **Transfer:** evaluate each bit independently with the table's Boolean
//! function, advancing upward for both operands and subtracting one from
//! r28. Preserve destination bits outside the requested span. No flags
//! change. Read source words as needed into a source latch. On the first
//! bit in a destination word, use its old value as the write buffer
//! (source read first if both are needed). For MOVBSU or NOTBSU covering
//! the entire destination word, initialize without reading that word;
//! the result replaces every bit. `FE_game` hwtest4 page 1 transfer timings
//! on an I/O-mapped source/read window support that absence of a full
//! destination read (hardware timing inference \[10]); Mednafen always
//! reads old destination data. For other operations and partial words
//! retain the read. Flush each complete destination word immediately and
//! flush a final short word once before retirement. For an empty transfer
//! no bus access or decrement occurs; normalize both offset and word
//! address pairs as Mednafen does.
//!
//! **Overlap:** live memory is read when a new source word is needed, with
//! a latched source word kept across destination writes until its own
//! boundary. The transfer is neither a pre-copy of the whole span nor a
//! bit-at-a-time read after each written bit. For an aligned source and
//! destination starting one word later, a completed destination store can
//! become the next source read. For equal addresses with differing offsets,
//! the source latch can outlive a store to that address. This is the
//! single-source word-buffer model (U-1707); the two search/transfer
//! measurements above do not establish overlap ordering.
//!
//! **Interruption:** transfer yields to guest IRQ/NMI after a destination
//! word has been applied (both beats on a split bus) and its progress is
//! published together. Search yields after a source-word boundary with
//! the remaining count and cursor committed. If the operation is already
//! complete, retire at PC+2 and use that PC for an accepted interrupt.
//! Otherwise leave PC at the instruction start before entry. Discard word
//! and opcode latches at guest exception/interrupt entry. RETI begins by
//! fetching the opcode again and using current r26–r30. A scheduler stop
//! alone retains opcode, cursor and word latches, any outstanding grant and
//! the next unapplied action. At the final data-write commit advance the
//! resume cursor exactly once. A stop after an applied write can expose the
//! pending progress publication, with the write marked applied; it must
//! never restart at the issue of that write. This gives one deterministic
//! commit order for transfers, including IRQ asserted between halfword
//! writes and overlapping copies. NEC specifies resumability; exact
//! hardware abort checks inside each microprogram are open (U-1707).
//!
//! **Clock contract:** charge 1 internal clock per instruction entry,
//! including a guest restart but excluding scheduler-only resume. Read and
//! write each actual data beat after paying 2 clocks. Search adds 1 per
//! source-word read. For example, a successful search reading N words
//! costs `1+3N` on a 32-bit bus, `1+5N` on a 16-bit bus, independent of
//! the matching bit within the final read. A transfer costs
//! `1+2*(read_beats+write_beats)`; count skipped destination reads as zero
//! and keep board waits separate. This adapts the reference beat timing to
//! the retail-observed search/transfer behavior (single-source timing
//! \[4]\[10]). Stock Mednafen charges only these beat/startup terms but
//! additionally issues the full destination reads and has the different
//! search cursor rules described above. NEC supplies larger alignment- and
//! result-dependent totals in tables 5-12–5-14. For example, empty up/down
//! search is 13/15 clocks, a one-word upward search is 29/31 on 32/16-bit
//! buses, and a word-aligned, whole-word transfer of at least three source
//! words is 6N+30 / 12N+30. `FE_game` page 1(b) timed searches at 45–75 clocks,
//! 150-bit operations at 105–150, and 1K-word MOVBSU/SCH1BSU at
//! 12.2/3.1 clocks per word in its loops. `PCFXemu` adds a fitted 30/35
//! clocks on transfer/search startup. The baseline uses the explicit
//! beat formula until the silicon startup and overlap timing are isolated
//! (U-1707).
//!
//! ## 7. Integer-only floating-point contract
//!
//! A normal binary32 datum is sign s, biased exponent e in 1..254 and
//! unsigned 24-bit significand M = 2²³ + fraction, giving value
//! `(-1)^s * M * 2^(e-150)`. When exponent and fraction are both zero, the
//! value is signed zero. Any e=255 value (any NaN or infinity) or e=0 with
//! a nonzero fraction is a reserved operand. Apply this validation to all
//! float source operands before classifying operations; CVT.WS consumes an
//! integer, so every source bit pattern is accepted. For binary operations
//! A is r[y], B is r[x]; a conversion reads r[x] only. CMPF.S writes no GPR;
//! all other defined forms write r[y]. The low ten extension bits are
//! ignored in the reference \[1]\[4].
//!
//! | b[15:10] (hex) | Mnemonic | Function | Reference clocks | NEC min–max (cache hit) |
//! |---:|---|---|---:|---|
//! | 00 | CMPF.S | exact ordered A vs B | 7 | 7–10 |
//! | 02 | CVT.WS | signed i32 B to binary32 | 6 | 5–16 |
//! | 03 | CVT.SW | binary32 B to signed i32, nearest even | 9 | 9–14 |
//! | 04 | ADDF.S | A+B | 9 | 9–28 |
//! | 05 | SUBF.S | A−B | 12 | 12–28 |
//! | 06 | MULF.S | A×B | 8 | 8–30 |
//! | 07 | DIVF.S | A÷B | 44 | 44 |
//! | 0b | TRNC.SW | binary32 B to signed i32, toward zero | 8 | 8–14 |
//! | any other | illegal | FF90, no FPU flag changes | 1 | — |
//!
//! **Rounding:** compute an exact signed value or equivalent integer
//! significand with guard, round and sticky information. For arithmetic and
//! CVT.WS normalize the magnitude, retain 24 significant bits, increment
//! if discarded bits exceed half a unit in the last place or equal it with
//! an odd retained significand. If the increment carries out, renormalize
//! and increment the unbounded binary exponent. Determine FPR from discarded
//! nonzero magnitude. Addition/subtraction must preserve a sticky bit
//! through alignment; multiplication may use a full 48-bit product;
//! division rounds from quotient bits with the nonzero remainder as sticky.
//! For CVT.SW round magnitude to an integer with the same tie rule;
//! TRNC.SW drops fractional bits. Reapply the sign with a widened
//! intermediate; `−2^31` is valid and `+2^31` is invalid. Check the
//! signed i32 limits after rounding. Successful conversion to integer sets
//! FPR iff a nonzero fractional part was discarded. CMPF.S compares signs
//! and magnitudes directly, with +0 and −0 equal. Do not compute a rounded
//! or flushed subtraction for comparison.
//!
//! **Signed zero:** addition of two equal-signed zeros keeps that sign.
//! Opposite-signed zeros and exact cancellation give +0. SUBF.S inverts B's
//! sign and applies the same addition rule. MULF.S and DIVF.S use sign
//! sA xor sB, including zero product or zero divided by nonzero. A float
//! result with zero magnitude always gives Z=1, S=CY=0 and OV=0, regardless
//! of the stored sign. A nonzero float sets S=CY to the sign, Z=0, OV=0.
//! CMPF.S sets Z on equality and S=CY when A<B, clears OV, and leaves sticky
//! flags alone unless there is a reserved operand. Successful conversion to
//! integer sets Z/S from the integer result, clears OV, preserves CY.
//! CVT.WS updates flags like a float result. These are official with signed
//! zero and exact comparison corroborated by the reference \[1]\[4].
//!
//! **Outcomes, in decreasing trap priority** (\[1]\[4]):
//!
//! | Condition | What is committed before entry or retirement |
//! |---|---|
//! | Reserved operand (FRO) | OR FRO into PSW. Suppress destination and CY/OV/S/Z. Trap FF60. |
//! | Invalid operation (FIV) | For either-sign 0÷0, or conversion outside i32 range, OR FIV into PSW. Suppress destination and CY/OV/S/Z. Trap FF70. |
//! | Float divide by zero (FZD) | Nonzero normal numerator, either-sign zero divisor: OR FZD into PSW, suppress destination and CY/OV/S/Z. Trap FF68. |
//! | Float overflow (FOV) | Rounded normal exponent E≥128 (E is unbiased): replace E by E−192, encode rounded significand/sign, write result and ordinary float-result flags, OR FOV and any FPR. Trap FF64. |
//! | Float underflow (FUD) | Rounded nonzero result with E<−126: write signed zero, ordinary flags for zero; OR FUD and FPR even if that tiny result was exact before flush. No trap. |
//! | Precision loss (FPR) | OR FPR, keep rounded/truncated result and normal flags. No trap. |
//! | Exact representable result | Commit the result and normal flags; preserve all sticky flags. |
//!
//! Trap entry saves the original instruction PC and the resulting PSW
//! including any newly set sticky bits. An existing sticky bit alone cannot
//! trigger a trap. Trap-killed operations preserve other sticky flags,
//! including conversion invalid with a fractional operand. Overflow can set
//! FOV together with FPR. NEC describes a corrected exponent on overflow
//! and its DIVF.S description calls the underflow result denormal; the
//! reference wraps by 192 and flushes every FPU operation, including DIVF.S.
//! Use the reference representation/flags until isolated retail tests
//! settle overflow and underflow edge cases (U-1708).
//!
//! **Examples for the integer soft-float implementation** (reference-based
//! arithmetic, not hardware results): `CVT.WS(0x0100_0001)` = `0x4b80_0000`
//! with FPR; `CVT.SW(0x3fc0_0000)` = 2 and TRNC.SW of that operand = 1, both
//! with FPR; `CVT.SW(0xcf00_0000)` = `0x8000_0000` without a new FP flag;
//! `CVT.SW(0x4f00_0000)` traps FIV. `MULF.S(0x8080_0000, 0x3f00_0000)` writes
//! `0x8000_0000` with Z/FUD/FPR, clears CY/S/OV. `MULF.S(0x7f00_0000, 0x4000_0000)`
//! writes `0x1f80_0000` with FOV before the trap. DIVF.S of
//! infinity by zero is FRO, and either-sign zero by either-sign zero is
//! FIV. CMPF.S of two distinct consecutive positive normals at the minimum
//! exponent must distinguish them without FUD/FPR.
//!
//! **Timing evidence:** `FE_game` hwtest page 13 timings include 21.1 clocks
//! for 1.5+1.5, MULF.S near 25 for normal operands, 9 with a zero operand,
//! and 26 with underflow (hw-measured probes \[10]). Exception-path totals
//! of 105.5 for MULF.S overflow and 84.3 for a reserved operand include the
//! handler and external fetch. `PCFXemu`'s added trap clocks are fitted,
//! not measured entry clocks. Use the fixed reference column for the
//! implementation baseline; operand-dependent FPP timings and sampling
//! remain U-1705/U-1708.
//!
//! ## 8. Table generator and state boundaries
//!
//! Stage 2 models the decoder as a total table over the first halfword with a
//! second decision only for FPP. A compact primary table of 64 rows can use
//! mask/value overrides for Format III and bit-string subcodes; an FPP row
//! directs the extension to its own 64-entry subtable. Keep format, length,
//! implicit register reads/writes, flags, and clock class with the form,
//! separate from operand indices and immediate values. Bcond carries a
//! condition index and distinct taken/fallthrough timing paths; SETF uses
//! the same predicate table. Width and previous-class decisions are runtime
//! paths. CAXI, BSTR, CHCW maintenance and abortable operations require
//! explicit continuations at observable checkpoints. This is a specification
//! of the model, with the generator inputs and lock rows owned by the CPU
//! implementation issue.
//!
//! Following ADR-0003 §§6.2–6.3, ADR-0004 and ADR-0007 D1 \[12]:
//!
//! 1. Use explicit stable form IDs and names. Exhaustively enumerate all
//!    65,536 first halfwords in the generator. Each must select exactly one
//!    form or the CPU's illegal form and its fetch length. Reject ambiguous
//!    mask rows, unreachable legal forms and holes without a defined illegal
//!    outcome. Check all 32 string selectors and all 64 FPP selectors,
//!    including ignored bits, length of illegal FPP, and no extension fetch
//!    for 0x32/0x36. Validate operand extraction, ignored bits, every
//!    branch/SETF predicate, and signed displacement extremes independently
//!    of the interpreter. Repeat generation byte-for-byte in check mode.
//! 2. Follow existing actions.txt handling. Declare each action's condition
//!    result set and revision, verify that declarations match used paths,
//!    and generate the V810 section of actions.lock. Hash the whole effective
//!    CPU behavior (decode, hand-written phases, helpers and generated
//!    behavior) against the trusted base, including a behavior revision in
//!    persisted continuation keys. Do not reuse retired action names or IDs.
//! 3. Generate continuations.lock from `(stable form ID, stable name, phase
//!    graph digest)` for the CPU forms including resume points. Digest the
//!    ordered path, bus kind/direction/width, timing/class decisions,
//!    checkpoint edges and action revisions. Retain prior released rows and
//!    provide migration or legacy dispatch when required by the state
//!    contract. Reject collisions, invalid slot/phase combinations, and
//!    uncommitted bus results before mutating live state.
//! 4. Every phase either advances time, changes a finite phase index, or
//!    yields. Validate bounded zero-time paths, and prove that synchronous
//!    write effects are applied once. Persist the instruction start PC,
//!    fetched halves/decoded form, operand and result latches required for
//!    the live phase, remaining internal clocks, and bus-grant/beat/commit
//!    state. Preserve prior-class timing, halt/fault/IRQ latches, cache data,
//!    validity and tag state, maintenance index, and partial BSTR read/write
//!    and progress state across cuts. Resume BSTR by stable phase and progress,
//!    without modeling all 2³² counter values as graph nodes. Keep host
//!    floating point, randomness, wall-clock time and threads out of the CPU.
//!
//! **Stage 2 fixtures:** decode every primary group and both extension
//! groups, including unused bits, illegal short/long saved PC and extension
//! reads. Exercise add/sub carry/borrow, shift count 0/31, alias r0/r30,
//! and two widths with a stop between beats. Measure pipeline examples with
//! cache hit, then change start alignment, width and waits independently.
//! Cover all CHCW commands, same tag/invalid sibling vs changed tag, ICE
//! off/on, both extension-boundary alignments, and distinct tag/valid bits
//! in dump and restore. Verify nested and fatal exceptions, masked IRQ,
//! level 15, RETI, HALT wakeup, IRQ before DIV/FPP commit, BSTR hit and
//! no-hit in each direction, overlap in both address orders, and interruption
//! before/after a store including the final partial word. Run FPU examples
//! above, sticky preservation, tie parity on each sign, overflow+inexact,
//! underflow boundary, and trap priority with destination sentinel values.
//! Run save/restore across every resumable phase with a counted bus observer
//! to detect dropped or duplicate reads/writes. Keep retail observations and
//! reference-derived expected values independently attributable.
//!
//! ## Profiles
//!
//! The core is generic over a [`Profile`], so a difference costs nothing at
//! run time. The Virtual Boy's processor, NVC, differs from the text above
//! in these points only (`doc-verified` \[13]):
//!
//! | Opcode (hex) | Mnemonic | Operation | Clocks |
//! |---|---|---|---:|
//! | p = 16 | CLI | PSW.ID = 0 | 12 |
//! | p = 1e | SEI | PSW.ID = 1 | 12 |
//! | p = 3e, `b[15:10]` = 08 | XB | swap the two low bytes of r[y] | 6 |
//! | p = 3e, `b[15:10]` = 09 | XH | swap the halfwords of r[y] | 1 |
//! | p = 3e, `b[15:10]` = 0a | REV | r[y] = r[x] with its 32 bits reversed | 22 |
//! | p = 3e, `b[15:10]` = 0c | MPYHW | r[y] = r[y] × low 17 bits of r[x], signed, low word | 9 |
//!
//! 1. None of them changes Z, S, OV or CY. PIR reads `0x0000_5346` and
//!    system register 30 reads 4.
//! 2. CLI and SEI ignore x and y; XB and XH ignore x. Whether XB and XH need
//!    r0 in x on hardware is open \[13].
//! 3. Mednafen 1.32.1 charges 1 clock for CLI and SEI and 2 for XB, XH and
//!    REV, and marks the last three as unknown. The documentation is used.
//! 4. The four long forms count as `Long` for a following load, as every FPP
//!    form does in \[4] (`single-source`).
//! 5. An interrupt that arrives during one of the six is taken after it.
//! 6. System register 29 holds 32 bits and 31 returns the absolute value of
//!    the word written to it. Reset clears both (project choice, U-4122).
//!    They are [`NvcRegisters`], outside the shared [`Snapshot`], and the
//!    machine has to save them beside it.
//! 7. A beat carries only the bytes of its width. The 16-bit bus of this
//!    console drives both lanes on a byte store, and a device that takes them
//!    reads [`Core::store_register`].
//!
//! A [`Snapshot`] does not record the profile; the machine that owns the core
//! identifies it. [`Core::restore`] decodes with its own profile, so it
//! refuses a state cut inside an instruction it does not have.
//!
//! ## Board integration
//!
//! The scheduler drives [`Core::advance`] at the next eligible edge, below
//! its exclusive limit. [`Event::Clock`] consumes one CPU interval.
//! [`Event::Request`] is a physical beat. The board may post it, then calls
//! [`Core::grant`] at grant and [`Core::complete_bus`] when its single effect
//! applies. Board waits and continued occupancy live on the board timeline.
//! A requested beat retains its sequence during retries. A delivered result
//! remains staged across a cut until the CPU consumes it.
//!
//! Persist [`Snapshot`] and the matching board receipt together. Validate
//! both before replacing the live machine. [`NvcCpu`] also has
//! [`NvcCpu::own_registers`]; [`Core::restore`] clears them, so call
//! [`NvcCpu::restore_own_registers`] after it. The board assigns the File
//! chunk identity and timestamps, including the edge of a retirement or
//! exception and the next eligible CPU edge.
//!
//! # Known unknowns
//!
//! - U-1700: Flag and address readiness, load/store overlap and branch hazards.
//! - U-1701: Refill burst timing outside the measured RAM cases and cache-off fetch.
//! - U-1702: ICC range wrapping, CEN extremes and preserved cache payload.
//! - U-1703: CHCW activation, maintenance clocks and interrupt latching.
//! - U-1704: IRQ/NMI/fatal entry timing, latch, ECR and HALT edges.
//! - U-1705: Exact DIV/FPP interrupt windows and operand-dependent timings.
//! - U-1706: Bit-search boundary, empty length and cursor observability on retail.
//! - U-1707: Bit transfer overlap, bus phases and partial-progress timing.
//! - U-1708: Soft-float edge encodings, sticky flags and trap timing.
//! - U-1709: CAXI lock visibility and mixed-width external timing.
//! - U-1710: Reserved system register and misaligned I/O profile across units.
//! - U-1711: Reserved encodings and primary holes on retail silicon.
//!
//! # References
//!
//! 1. NEC, *V810 Family 32-Bit Microprocessor User's Manual, Architecture*,
//!    U10082EJ1V0UM00, 1st ed., October 1995. §§2–4 (registers, data and
//!    alignment), §5.1 and Appendix C (fields and opcodes), §§5.3–5.4
//!    (instruction behavior and timing), §§6–9 (events, cache, trap, reset).
//!    <https://files.virtual-boy.com/download/978644/u10082ej1v0um00.pdf>
//! 2. NEC, *V805, V810 User's Manual, Hardware*, U10661EJ5V0UM00, 5th ed.,
//!    September 1996. §§2.3, 3.2–3.3 and 4 (pin functions, external bus,
//!    dynamic bus sizing, pulse and wait behavior).
//!    <https://files.virtual-boy.com/download/978646/u10661ej5v0um00.pdf>
//! 3. NEC, *`µPD70732` V810 Data Sheet*, U10691EJ3V0DS00, 3rd ed., September
//!    1996. Features, software architecture, exception and bus-cycle tables.
//!    <https://files.virtual-boy.com/download/978645/u10691ej3v0ds00.pdf>
//! 4. Mednafen 1.32.1 official source, PC-FX accurate CPU mode, source
//!    archive SHA-256 `de7eb94ab66212ae7758376524368a8ab208234b33796625ca630547dbc83832`.
//!    `src/hw_cpu/v810/v810_cpu.cpp:97–329,503–624,825–990,1090–1122,1126–1448`;
//!    `src/hw_cpu/v810/v810_cpu.h:45–79,339`;
//!    `src/hw_cpu/v810/v810_oploop.inc:39–195,197–613,616–853,860–1128`;
//!    `src/hw_cpu/v810/v810_fp_ops.cpp:44–410`;
//!    `src/pcfx/pcfx.h:36`; `src/pcfx/pcfx.cpp:784–820,1090–1092`.
//!    <https://mednafen.github.io/releases/>
//! 5. PC-FX Programming Notes, commit `276ed1ccf348c90f17b4e6b1944c932399fcb824`,
//!    `README.md:99–128` (pipeline and cache overview, single-source).
//!    <https://github.com/pcfx-devel/PC-FX_Programming_Notes/tree/276ed1ccf348c90f17b4e6b1944c932399fcb824>
//! 6. `PCFXemu` at `46e09734a9204c0bee09736bc54c68ba358abf55`,
//!    `docs/V810_HUC6272_AUDIT_V14.md:3–16,23`,
//!    `docs/HARDWARE_TESTS_REQUIRED.md:124` (audit and proposed probes).
//!    <https://github.com/gameblabla/pcfxemu/blob/46e09734a9204c0bee09736bc54c68ba358abf55/docs/V810_HUC6272_AUDIT_V14.md>
//! 7. Same `PCFXemu` revision, `docs/DIAG12_HW_FIT.md:1–27,40–43`
//!    (console-photo measurements K16–K19 and separately identified fits).
//!    <https://github.com/gameblabla/pcfxemu/blob/46e09734a9204c0bee09736bc54c68ba358abf55/docs/DIAG12_HW_FIT.md>
//! 8. Same `PCFXemu` revision, `docs/FE_LAB_HW_FIT.md:1–50`
//!    (named capture, console timing results and fitted external costs).
//!    <https://github.com/gameblabla/pcfxemu/blob/46e09734a9204c0bee09736bc54c68ba358abf55/docs/FE_LAB_HW_FIT.md>
//! 9. Same `PCFXemu` revision, `docs/HWTEST_P11_REPORT.md:1–52`
//!    (named console video and tabulated once-per-line board holds).
//!    `docs/tank3d-hwtest6.md:1–48` reports console video/graphics outcomes;
//!    it does not isolate a V810 instruction or phase.
//!    <https://github.com/gameblabla/pcfxemu/blob/46e09734a9204c0bee09736bc54c68ba358abf55/docs/HWTEST_P11_REPORT.md>
//! 10. Same `PCFXemu` revision, measured `FE_game` console results transcribed
//!     with their capture dates and test pages in comments. CPU readiness
//!     and fetch `mednafen/hw_cpu/v810/v810_cpu.c:286–396,469–470,528–531`;
//!     registers and cache commands `v810_cpu.c:192–200,240–243,626–631,849–856`;
//!     memory alignment, strings, and FPU `v810_cpu.c:887–896,1161–1166,1226–1230,
//!     1495–1557`; address trap, stores, ports, control and IRQ
//!     `mednafen/hw_cpu/v810/v810_oploop.inc:111–115,769–772,801–823,909,
//!     958–991,1024–1067,1091,1147–1149`. Probe outcomes are hardware evidence;
//!     the surrounding emulator expressions and timings fitted from them are
//!     single-source.
//!     <https://github.com/gameblabla/pcfxemu/tree/46e09734a9204c0bee09736bc54c68ba358abf55/mednafen/hw_cpu/v810>
//! 11. Same `PCFXemu` revision, `docs/v810-ktrace.md:1–31` (emulator trace);
//!     PC-FX Toolchain `0ba9e9814ece14c29206aa9bcad1c74f9432ed19`,
//!     `PCFX_Skills/pcfx-v810-cpu-model/SKILL.md:54–87,120–197` (fitted model).
//!     <https://github.com/gameblabla/pcfxemu/blob/46e09734a9204c0bee09736bc54c68ba358abf55/docs/v810-ktrace.md>
//! 12. `TopEmu` ADR-0003, ADR-0004 and ADR-0007 D1; generator examples in
//!     `tools/tablegen/src/main.rs`, `validate.rs` and `locks.rs`, plus
//!     compound opcode handling in `tools/tablegen/src/z80/validate.rs`.
//! 13. Guy Perfect, *Virtual Boy Sacred Tech Scroll*,
//!     <https://perfectkiosk.net/stsvb.html>, section "CPU" (system
//!     registers, "Nintendo" and "Extended" instructions), read 2026-12-24.
//!
//! ## Clean-room provenance
//!
//! Research for S-FX-CPU #643 examined the NEC manuals and documentation,
//! Mednafen's accurate PC-FX CPU source, and the pinned `PCFXemu` timing
//! reports and code comments. The author of this header is exposed to
//! those implementations and may also implement this CPU. Stage 2 uses
//! this specification and its own fixtures. All tables and rules here
//! express hardware facts or named reference behavior in original wording;
//! no implementation source, vendor code, media or dumps are included.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "register and instruction arithmetic uses explicit fixed-width bit patterns"
)]

/// Initial instruction address after reset, NEC Architecture manual §9.
pub const RESET_VECTOR: u32 = 0xffff_fff0;

/// Total instruction-cache payload bytes, NEC Architecture manual §7.
pub const ICACHE_BYTES: usize = 1024;

/// Direct-mapped instruction-cache entry count, NEC Architecture manual §7.
pub const ICACHE_ENTRIES: usize = 128;

/// Independently valid instruction-cache payload bytes, NEC Architecture manual §7.
pub const ICACHE_SUBBLOCK_BYTES: usize = 4;

mod bus;
mod cache;
mod cpu;
mod decode;
mod execute;
mod float;
mod leap;
mod profile;
pub mod psw;
mod state;
mod string;

pub use bus::{Beat, Bus, BusResult, BusState, Grant, Lock, Space, Width, WordBus};
pub use cpu::{
    AccessError, Core, Cpu, Event, Exception, ExceptionKind, Halt, InterruptLines, NvcCpu,
    Retirement,
};
pub use decode::{
    BEHAVIOUR_REV, BRANCH_NAMES, Class, Flags, Form, Format, Implicit, Instruction, Op, Path,
    condition, decode, decode_as, instruction_len,
};
pub use leap::{Leap, Memory};
pub use profile::{Nvc, NvcRegisters, PcFx, Profile};
pub use state::{Continuation, Phase, Snapshot};
