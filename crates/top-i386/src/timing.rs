// SPDX-License-Identifier: MPL-2.0
//! # Intel 80386SX timing
//!
//! Page numbers refer to the Intel manuals in the [crate references](crate#references).
//!
//! 1. **Clock model** (official, \[2], pp. 10, 80). Counts are processor
//!    clocks (two CLK2 periods each), with the instruction ready to execute,
//!    no waits, HOLD delays or exceptions. Add one clock to an effective
//!    address that uses two general registers. Add one clock per data wait
//!    state. Table notation uses `r/m` for register/memory counts, `=` for
//!    the same count in both columns, and `—` for a missing count. `m` counts
//!    the components of the next executed instruction: each prefix, opcode,
//!    ModR/M and SIB byte counts once, and each whole displacement and
//!    immediate field counts once. `n` counts actual string iterations.
//!    Intel estimates that fetch stalls put program totals about 5% above
//!    these counts on average (\[2], p. 80). This is an estimate, not a
//!    per-instruction surcharge.
//! 2. **Bus and alignment** (official, \[2], pp. 43, 45–55, 80). A byte or
//!    even word needs one transfer. An odd word needs two byte transfers,
//!    an even doubleword needs two word transfers, and an odd doubleword
//!    needs one word and two byte transfers. Each enabled byte lane comes
//!    from the corresponding half of the 16-bit bus. Split data and port
//!    transfers hold off HOLD acknowledgment through the last fragment.
//!    An unpipelined cycle
//!    takes T1 then T2 at minimum; READY# ends the cycle and additional
//!    states accommodate waits. With NA# and a pending request, T2P
//!    presents the next address before the current data phase completes.
//!    From idle the transition takes T1–T2–T2P, then pipelined cycles may
//!    use just T1P–T2P. A cycle ending in T2 or T2I leaves the next address
//!    unpipelined. For the starred table entries add 2/4 clocks for an odd
//!    word or even doubleword and 4/8 for an odd doubleword (single/double
//!    asterisk). The marks reproduce Intel's adjustments, including where
//!    they differ between modes or are absent from similar forms.
//! 3. **Prefetch** (official, \[2], pp. 6, 10, 36, 55, 80 and \[5],
//!    pp. 2-2–2-4). The raw queue holds 16 bytes, separate from the decoded
//!    instruction queue (three entries in the DX pipeline). The SX fetch
//!    unit is two bytes. A pending
//!    data request has priority at bus arbitration. Prefetch requests
//!    fill otherwise available slots until the decode and prefetch queues
//!    fill. A taken transfer restarts the stream at its destination. Intel
//!    specifies a jump after changing the paging mode to discard queued
//!    bytes fetched under the old translation.
//! 4. **Instruction counts** (official, \[2], table 9-1, pp. 81–94).
//!    The first column also applies in virtual 8086 mode where permitted,
//!    except for port operations and transfers through protected gates.
//!
//! | Form | Real | Protected | SX p. |
//! |---|---:|---:|---:|
//! | MOV r→r/m; r/m→r; imm→r/m | `2/2; 2/4; 2/2` | `2/2*; 2/4*; 2/2*` | 81 |
//! | MOV imm→r (short); moffs→acc; acc→moffs | `2; 4*; 2*` | = | 81 |
//! | MOV r/m→Sreg; Sreg→r/m | `2/5; 2/2` | `22/23; 2/2` | 81 |
//! | MOVSX, MOVZX | `3/6*` | = | 81 |
//! | PUSH r/m; short r, Sreg or imm; PUSHA/AD | `5/7*; 2; 18` | `7/9*; 4; 34` | 81 |
//! | POP r/m; short r; Sreg; POPA/AD | `5/7; 6; 7; 24` | `7/9; 6; 25; 40` | 81 |
//! | XCHG r with r/m; short accumulator form | `3/5**; 3` | = | 81 |
//! | IN imm; IN DX; OUT imm; OUT DX | `12*; 13*; 10*; 11*` | `6*/26*; 7*/27*; 4*/24*; 5*/25*` | 81 |
//! | LEA | 2 | = | 81 |
//! | LDS, LES, LGS, LSS; LFS | `7*; 7*` | `26*/28*; 29*/31*` | 82 |
//! | CLC, CLD, CMC, LAHF, STC | 2 | = | 82 |
//! | STD | — | — | 82 |
//! | CLI, STI; CLTS, POPF/D; PUSHF/D; SAHF | `8; 5; 4; 3` | = | 82 |
//! | ADD, ADC, SUB, SBB, AND, OR, XOR: r,r; mem destination; mem source; imm→r/m; acc imm | `2; 7**; 6*; 2/7**; 2` (AND imm→mem `7*`) | `2; 7**; 6*; 2/7**; 2` | 82–85 |
//! | CMP r,r; opcodes 38/39 with mem; 3A/3B with mem; imm with r/m; acc imm | `2; 5*; 6*; 2/5*; 2` | = | 83 |
//! | TEST r/m with r or imm; acc imm | `2/5*; 2` | = | 85 |
//! | INC r/m; DEC r/m; short INC/DEC r; NEG; NOT | `2/6**; 2/6; 2; 2/6*; 2/6**` | = | 82–85 |
//! | AAA, AAS, DAA, DAS; AAD; AAM | `4; 19; 17` | = | 83–84 |
//! | CBW/CWDE; CWD/CDQ | `3; 2` | = | 84 |
//! | MUL, IMUL without immediate: byte; word; doubleword | `12–17/15–20*; 12–25/15–28*; 12–41/17–46*` | = | 83 |
//! | IMUL with immediate: word; doubleword | `13–26; 13–42` | `13–26/14–27; 13–42/16–45` | 83 |
//! | DIV: byte; word; doubleword | `14/17; 22/25; 38/43` | = | 84 |
//! | IDIV: byte; word; doubleword | `19/22; 27/30; 43/48` | = | 84 |
//! | ROL/ROR/SAL/SAR/SHL/SHR: count 1; CL or immediate | `3/7**; 3/7*` | = | 84 |
//! | RCL/RCR (all counts); SHLD/SHRD (both count forms) | `9/10*; 3/7**` | = | 84 |
//! | CMPS; LODS; MOVS; SCAS; STOS; XLAT | `10*; 5; 7; 7*; 4*; 5*` | `10*; 5*; 7**; 7*; 4*; 5*` | 85 |
//! | INS; OUTS | `15; 14` | `9*/29**; 8*/28*` | 85 |
//! | REP(E/NE) CMPS; REP(E/NE) SCAS; REP LODS; REP MOVS; REP STOS | `5+9n**; 5+8n*; 5+6n*; 7+4n*; 5+5n*` | same except REP MOVS `7+4n**` | 85–86 |
//! | REP INS; REP OUTS | `13+6n*; 12+5n*` | `7+6n*/27+6n*; 6+5n*/26+5n*` | 86 |
//! | BSF/BSR (`k` unsuccessful bit tests before the set bit) | `10+3k*` | `10+3k**` | 86 |
//! | BT imm; BT r; BTC/BTR/BTS imm; BTC/BTR/BTS r | `3/6*; 3/12*; 6/8*; 6/13*` | = | 86 |
//! | CALL near direct; near indirect r/m | `7+m*; (7+m*)/(10+m*)` | `9+m*; (9+m)/(12+m*)` | 86 |
//! | CALL far direct; far indirect | `17+m*; 30+m` | `42+m*; 46+m` | 86–87 |
//! | CALL gate direct: same level; inner, zero params; inner, `x` params | N/A | `64+m; 98+m; 106+8x+m` | 87 |
//! | CALL gate indirect: same level; inner, zero params; inner, `x` params | N/A | `68+m; 102+m; 110+8x+m` | 87 |
//! | JMP short/near direct; near indirect; far direct; far indirect | `7+m; (9+m)/(14+m); 16+m; 17+m` | `7+m; (9+m)/(14+m); 31+m; 31+m` | 87 |
//! | JMP via call gate, direct; indirect | N/A | `53+m; 49+m` | 87 |
//! | RET near; far same level; far outer level (each with or without immediate) | — | `12+m; 36+m; 72` | 88 |
//! | All Jcc, short or near (taken / fall-through) | `7+m / 3` | = | 88–89 |
//! | JCXZ/JECXZ (taken / fall-through); LOOP/LOOPE/LOOPNE | `9+m / 5; 11+m` | = | 89 |
//! | All `SETcc` | `4/5*` | = | 89–90 |
//! | ENTER levels 0, 1, `L>1`; LEAVE | `10, 14, 17+8(L−1); 4` | = | 90 |
//! | INT imm; INT3; INTO taken; BOUND failed | `37; 33; 35; 44` | see gates below | 91–92 |
//! | INTO fall-through; BOUND in range | `3; 10` | = | 91 |
//! | IRET/D: real; protected same or outer level; within task to virtual 8086 | 24 | `42 / 86; 113` | 92 |
//! | HLT; NOP; WAIT (BUSY# inactive) | `5; 3; 6` | = | 92 |
//! | MOV to CR0, CR2, CR3; MOV from control register | `10, 4, 5; 6` | = | 92 |
//! | MOV to DR0–3, DR6–7; MOV from DR0–3, DR6–7 | `22, 16; 22, 14` | = | 92 |
//! | MOV to/from TR6–7 | 12 | = | 92 |
//! | ESC | coprocessor dependent | = | 93 |
//! | Address/operand size, segment overrides, LOCK | 0 | = | 93 |
//! | ARPL; LAR; LSL byte/page granular | N/A | `20/21**; 15/16*; (20/21*)/(25/26*)` | 93 |
//! | LGDT/LIDT; SGDT/SIDT; LMSW; SMSW | `11*; 9*; 10/13; 2/2*` | `11*; 9*; 10/13*; 2/2*` | 93–94 |
//! | LLDT; LTR; SLDT/STR; VERR; VERW | N/A | `20/24*; 23/27*; 2/2*; 10/11*; 15/16*` | 93–94 |
//!
//! 5. **Timing qualifiers** (official, \[2], pp. 81–94). Protected port
//!    timing pairs are for CPL ≤ IOPL / CPL > IOPL with I/O permitted by
//!    the bitmap. Virtual 8086 scalar IN/OUT (immediate, DX) take 26/27
//!    and 24/25 clocks, respectively. Virtual INS/OUTS take 29/28 clocks.
//!    Intel gives no separate virtual REP INS/OUTS count. A denied
//!    port raises #GP. For a virtual 8086 denial use the INT3 delivery
//!    count (\[2], p. 86).
//!    For LDS/LES/LFS/LGS/LSS the protected pair describes the two
//!    pointer widths (inferred from the split offset transfer).
//!    Memory XCHG locks automatically.
//!
//!    Multiply uses early-out timing. The official rule for nonzero
//!    multiplier `m` is `max(ceil(log2(abs(m))), 3) + b` (\[1],
//!    pp. 17-63, 17-116; \[2], pp. 83, 94). The SX register/memory
//!    constants are 9/12 without immediate and 10/11 with immediate.
//!    At `abs(m)=2^k` use `max(k, 3) + b`; at `m=0` or `m=1` use
//!    `3+b` (inferred for these exact inputs, pending SX measurements).
//!    Inferred alignment rule for the printed doubleword memory multiply
//!    ranges: the two clocks for the even-address split are already in
//!    the range. Add zero for an even address and two more for an odd
//!    one. Apply the usual star adjustment to narrower forms.
//!
//!    The SX STD cells are blank. Use two clocks as an inference from
//!    the DX PRM (\[1], p. 17-162; \[2], p. 82).
//!
//!    The SX has no real-mode count for RET. Use `12+m` for a near return,
//!    the protected SX count, because the DX PRM gives one near count for
//!    both modes. Use the DX count `18+m` for a far return (inferred,
//!    \[1], `RET`). A LOOP that falls through takes the printed `11+m`,
//!    with `m` of the next instruction (inferred). U-4727.
//!
//! 6. **Protected gate and task counts** (official, \[2], pp. 87, 91–92).
//!    Each task cell lists destinations in order: 286 TSS, 386 TSS with
//!    VM=0, 386 TSS with VM=1. The last column is for interrupt/trap gates
//!    with same-level, inner-level, and virtual-to-ring-0 destinations.
//!
//! | Operation | 286 source | 386 source, VM=0 | 386 source, VM=1 | Interrupt/trap gate |
//! |---|---|---|---|---|
//! | CALL far direct | 285, 310, 229 | 285, 392, 309 | — | N/A |
//! | CALL far indirect | —, —, — | —, 399, — | — | N/A |
//! | JMP far direct | —, —, — | —, —, 395 | — | N/A |
//! | JMP far indirect | —, —, — | —, 328, — | — | N/A |
//! | INT imm | 438, 465, 382 | 440, 467, 384 | 445, 472, — | 71, 111, 275 |
//! | INT3 | 382, 409, 326 | 384, 411, 328 | 389, 416, — | 71, 111, 223 |
//! | INTO taken | 384, 411, 328 | —, 413, 329 | 391, 418, — | 71, 111, 223 |
//! | BOUND failed | 358, 388, 335 | 368, 398, 347 | 368, 398, — | 71, 111, 223 |
//! | IRET/D, nested task | 285, 318, 267 | 324, 328, 377 | N/A | N/A |
//!
//! 7. **Exception and interrupt entry** (inferred, \[2], pp. 56,
//!    86, 91). Use the INT3 count for delivery in the same mode and
//!    through the same gate: 33 in real mode, 71/111 for same/inner
//!    level, 223 from virtual 8086 to ring 0, and the INT3 task row
//!    for a matching task transition. A virtual 8086 port denial is
//!    the official case (p. 86). The count estimates entry, not time spent
//!    reaching a fault or waiting for INTR to become eligible. INTR
//!    has a separate pair of external acknowledge cycles (crate rule
//!    13). Any additional clock cost of pushing an error code, and
//!    the overlap of INTA with entry, remain unmeasured.
//!
//! # Known unknowns
//!
//! - U-4721 covers the sequence of transfers at odd addresses. U-4725,
//!   U-4726 and U-4727 cover the gaps below.
//! - Exact queue refill boundaries and clock counts for blank or malformed
//!   entries are unknown. This includes real RET, many far task switches,
//!   and INTO from a protected 386 task to a 286 task, whose timing cell
//!   contains a processor name. Neither reference distinguishes LOOP
//!   fall-through timing (\[1], p. 17-104 and \[2], p. 89).
//! - Measure multiply clocks at zero, one and exact powers of two, and
//!   verify whether the doubleword memory ranges already include the
//!   aligned split cost.
//! - Measure exception and hardware interrupt delivery for each gate
//!   class, including the cost of pushing an error code and INTA overlap.
//!   The INT3 proxy is sourced for a denied port only.
