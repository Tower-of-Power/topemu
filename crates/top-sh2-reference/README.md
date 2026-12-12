<!-- SPDX-License-Identifier: MPL-2.0 -->
# top-sh2-reference

A deliberately slow, stage-level model of the SH7604 CPU core: the
independent reference that ADR-0004 §6.3 requires before the SH-2 fold
(`top-sh7604`) can be qualified. It is written from
[S-SH2](../../docs/specs/32x/sh7604.md), the Hitachi SH-1/SH-2 programming
manual (P, chapter 7) and the SH7604 hardware manual (H). Its author did not
read the fold's code; the lockstep harness (`top-sh2-lockstep`) is the only
crate that names both, and `tools/arch_lint.py` forbids either core from
depending on the other.

It is std, outside the core layer, and has no workspace dependencies.

## What it models

- **Five stages, slot by slot.** Every instruction has a list of stages
  after IF (`Id`, `Ex`, `Ma`, `MaWb`, `Bubble`) taken from P figs. 7.10–7.97.
  A slot holds at most one instruction per stage kind (P §7.2.2). An
  instruction that cannot start its next stage holds the unit of the stage
  it last occupied, so everything younger waits behind it.
- **Slot length, state by state** (P §7.2.3, §7.4). The memory port serves
  the MA first, then the IF. A slot with an MA and a real IF lasts MA + IF
  states (split). A silent `if` (upper half of a fetched longword) takes
  one state and no port. Bus transactions are issued at the clock the port
  reaches them, and each lasts what the board answers.
- **Fetch.** 32-bit fetches from the cache or memory yield two words; a
  redirect to a word boundary fetches only that word (P §7.4.2). A latch
  holds fetched instructions until ID (capacity per U-0180).
- **Next-ID stalls** per instruction class: memory logic 2, TAS 3, LDC.L 2,
  STC.L 1, MAC/DMUL/MUL.L 1 (P figs. 7.23, 7.34, 7.63, 7.75, 7.76, 7.84,
  7.85).
- **Delayed branches.** The slot's ID is held until the branch has finished
  (one `Bubble` for BRA/BSR/BRAF/BSRF/JMP/JSR/RTS and taken BT/S, BF/S, P
  figs. 7.80, 7.82; RTE's slot waits for both stack reads, fig. 7.92). The
  target IF happens in the slot after EX (after the second MA for RTE).
  Targets are latched before the slot executes. PC-relative operands in a
  taken slot use the destination + 2 as base (S-SH2 "B").
- **Load-use** split (P §7.5) on the slot holding the load's MA(+WB) and the
  next instruction's EX, with the two exemptions of §7.5 (STS MACH/MACL,Rn
  counts as a load there, fig. 7.90); which operand roles count is U-0026.
- **Multiplier.** MA stages that access the multiplier are extended until
  the running `mm` clocks end; the issuing MA starts 2 (MULS.W, MAC.W) or 4
  (MUL.L, DMULx.L, MAC.L) clocks of `mm` counted in clocks, "regardless of
  slot" (P §7.7.2). U-0045 selects whether STS/LDS/CLRMAC wait.
- **Interrupts** are sampled at the ID stage of the instruction they
  replace (P §7.7.7): the first clock of a slot that does not split, the
  first clock of the latter half of a split slot (P §7.4.1, figs. 7.4,
  7.6). Never at a delay slot (H §4.6.1, U-0028) nor after LDC/STC/LDS/STS
  (H table 4.10). A clean IRL change reaches that sample 5 states later
  (H table 5.8, fig. 5.7); U-0048's consecutive equal samples, one per
  clock, count inside those 5. An FRT request reaches it 2 states after it
  rises (H table 5.8, NMI/peripheral cell). Autovector 64 + level/2.
- **Exceptions**: interrupt (IF ID EX EX MA MA EX MA EX EX), illegal and
  slot-illegal (IF ID EX EX MA MA MA EX EX), TRAPA (IF ID EX EX MA MA MA EX
  EX); SR pushed then PC, then the vector read; handler IF in the slot of
  the final EX (P figs. 7.93, 7.95–7.97). Slot-illegal stacks the delayed
  branch's destination (H table 4.11).
- **FRT** (S-SH2 "DMA and peripherals", "Peripheral control fields"):
  FRC at φ/8, /32, /128, compare A/B, CCLRA, overflow, TIER, the
  high/low temporary register, and the INTC registers that route it (IPRB,
  VCRC, VCRD). Its request competes with IRL at the ID sample.
- **Cache** (H §8 via S-SH2): 64 × 4 × 16, the six-bit LRU table of the
  spec, two-way mode, write-through without allocation, rotated fill
  A+4, A+8, A+12, A (critical longword last), ID/OD replacement inhibit,
  cache-through, associative purge, address and data arrays, CCR with CP.
- **All 142 instruction forms** with the S-SH2 semantics (DIV1 with m = n,
  MAC with n = m, MAC.L 48-bit and MAC.W 32-bit saturation, U-0182).

## Readings the reference takes where the manual leaves a choice

| Reading | Source | Status |
|---|---|---|
| Overrun IFs after a redirect decoded in ID: taken BT/BF and BT/S/BF/S 2 words (A+2, A+4; the IF of A+4 is real at A ≡ 0), BRA/BSR/BRAF/BSRF/JMP/JSR/RTS and RTE 1 (the slot's longword only), TRAPA 2, interrupt/illegal 1. `u0180_branch_overrun` selects *RTE overrun one* (Mednafen) and *no branch overrun* (srg320) | S-SH2 "Fetch past a redirect" (C4): P figs. 7.78, 7.80, 7.82, 7.92 for branches and RTE; figs. 7.93, 7.95–7.97 for exceptions, which that table leaves out | branches official/consensus; RTE official drawing, still U-0180 |
| The delayed-branch slot waits in ID (the IF latch is free), so the word after the slot is fetched in the branch's EX slot | fig. 7.80 draws exactly that for BT/S | interpretation |
| Instructions stalled by a next-ID stall wait in the IF latch (no further IF) | fig. 7.75 (third instruction's IF after the stall) | official for the drawn case |
| Interrupt sample at the ID stage's clock: the slot start, or the start of the latter half of a split slot | P §7.7.7 "received during the ID stage"; §7.4.1 and fig. 7.6 put ID in the latter half of a split slot; fig. 7.4 draws every stage of an unsplit slot at its start | official drawing (S-SH2 "Rulings from the final lockstep") |
| IRL: a clean level change reaches the ID sample 5 states later; the U-0048 samples count inside the 5 | H table 5.8 ("compare identified interrupt priority with SR mask level", IRL 5) and fig. 5.7 | official total; the split between filter and compare is U-0048 |
| The noise canceller samples the pins every clock from reset, so the first ID after reset sees a level asserted during the cold first fetch | H fig. 5.9 draws the canceller running continuously | official drawing (S-SH2 "Lockstep rulings, round 2") |
| A delay slot is decoded in the branch's EX slot, but its drawn ID is one slot later (three after RTE's EX, four under U-0027 `ExtraIdStall`). When it is slot-illegal, no IF runs before that drawn ID, and the exception's next IF is in the slot of the drawn ID | P figs. 7.80, 7.82, 7.92, 7.97 | official drawing (round 2) |
| Illegal instruction: one overrun IF (the next instruction), none for the third | fig. 7.97 puts the third IF in parentheses; Mednafen and srg320 fetch only the next | U-0186 |
| A multiplier-extended MA starts its memory access at the slot start | P §7.7.2 "the bus cycle of that MA is extended" | interpretation |
| Every MA stage, including internal multiplier accesses and TST.B's second MA, splits against a real IF | table 7.2 "MA contends with IF" for those classes | official as listed |
| LRU pattern with no victim (software-written): no allocation | H gives none | spec question |
| Untaken BT/S: the slot-illegal "destination" is the fall-through | H table 4.11 does not cover it | interpretation under U-0183 = Slot |
| Write hits update LRU | S-SH2 "LRU after hit or allocation" | official wording |
| FRT prescaler counts from power-on: FRC counts at the end of every 8th/32nd/128th clock since power-on (`Init::frt_phase` places the core's clock 0) | S-SH2 gives the divisors, not the phase | interpretation |
| Compare match is signalled at the count update that leaves the matching value, which sets the flag; with CCLRA that update loads 0. A value written into FRC that equals OCR matches at the next update | H §11.4.6, figs. 11.7, 11.11 | official (the written-value case is derived from §11.4.6) |
| FRT register writes take effect at the end of the write cycle. Count edges inside an FRC lower-byte write cycle are lost; a CCLRA clear inside it wins over the write; an OCR lower-byte write cycle disables the match inside it. Reads sample at the access's first clock | H figs. 11.14–11.16, §11.7 items 2–4; reads: none | writes official drawing; read clock U-0185 |
| FTCSR flags clear only where 0 is written after a read that returned 1 | S-SH2 "Read flag set then write zero to clear" | official wording |
| The FRT request is a level, visible to the ID sample 2 states after it rises; no noise canceller; higher level wins, IRL first at equal levels; vector VCRC[6:0] (compare), VCRC[14:8] (capture), VCRD[14:8] (overflow) | S-SH2 INTC paragraph, H table 5.4 order, H table 5.8 (NMI and peripheral module share the 2-state cell) | official order and latency, vector bit fields interpretation |
| On-chip access cost: FRT registers 11 states, CCR and INTC 4 | S-SH2, Technical Bulletin 32 (research §7.3). H §11.7 item 1 gives 3–12 for the FRT depending on the φ/4 timer-drive phase | single-source; U-0185 |

## Hypotheses

`Hypotheses` has one field per open unknown that changes the CPU core, named
by its number: U-0026, U-0027, U-0028 (negative control only), U-0033,
U-0034, U-0035, U-0045, U-0048, U-0180 (fetch-ahead and, as
`u0180_branch_overrun`, the redirect overrun of C4), U-0181, U-0182, U-0183.
Peripheral and board unknowns are not here.

## Not modelled

Address errors (flagged in `unmodelled()`, the run is then invalid), NMI,
user break, on-chip peripherals other than CCR and the FRT (internal clocks
only; no input capture, no external clock, no FTOA/FTOB output), DMA, SLEEP
and standby, manual reset, external vector mode. Instruction-boundary records are
emitted at in-order retirement with the register file in program order and
the EX start as the boundary time (P §7.3).
