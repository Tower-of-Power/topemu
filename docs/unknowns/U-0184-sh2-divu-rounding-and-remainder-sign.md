---
system: 32x
component: "SH-2 DIVU"
question: "Which way does a normal DIVU quotient round, and which sign does the remainder take? H §10 does not say toward zero"
impact: medium
impact_note: "every non-overflow signed division"
---
# U-0184 — DIVU rounding direction and remainder sign

- System: `32x`
- Component: SH-2 DIVU
- Impact: **medium** — every normal (non-overflow) signed division; overflow saturation itself is specified
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

For a DIVU operation that completes in 39 cycles, which way does the quotient round, and which operand's sign does the remainder follow?

## Why it matters

H §10 says the operation is signed, writes a 32-bit remainder to DVDNTH and a 32-bit quotient to DVDNTL (and to DVDNT for the 32-bit form). It never says "toward zero", "toward −∞", or how the remainder is signed. The overflow paragraph's parenthetical (two negative operands, quotient at the maximum, remainder negative) describes the overflow edge, not the normal rule. An implementer who copies host signed division gets toward-zero and a remainder whose sign follows the dividend. That is a convention, not a sentence in the manual. The 6-cycle intermediate bit pattern remains [U-0046](U-0046-sh2-divu-intermediate-and-timing-vectors.md) and is not this question.

## What the references say

- **Hitachi SH7604 hardware manual, §§10.3.1–10.3.3** — signed; 39 cycles normally and 6 on overflow; remainder and quotient registers as above. Overflow is a result outside signed 32 bits, illustrated by division of two negative numbers whose quotient is the maximum value and whose remainder is negative, or by a zero divisor. No rounding word appears in §10 (`official` for what is printed; `unknown` for the direction).
- **docs/research/sh2-deep-dive.md, §6.3** — jgenesis's 32-bit path uses the host signed division (`single-source` for that core). Host division is not a citation of the manual. Kronos, Ymir and MAME were not compared for the remainder sign in that note.

## How it could be settled

On silicon, run 32/32 and 64/32 cases with every sign combination, including dividends that are not multiples of the divisor, and read DVDNTH and DVDNTL after 39 cycles. Separately record INT_MIN / −1, which is the overflow example and must take the 6-cycle path rather than this rule. A self-measuring ROM is enough. No pin trace is required.

## Current implementation choice

The current choice is implemented in `crates/top-sh7604/src/master.rs` (`Config::divide_floor`). The 32X selects it in `crates/top-core/src/x32/pair.rs` (`CONFIG`).
