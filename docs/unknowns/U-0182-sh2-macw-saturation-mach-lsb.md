---
system: 32x
component: "SH-2 MAC"
question: "On SH-2, does saturated MAC.W set MACH bit 0, as §6.31 prose says, or skip that write, as the operation marks SH-1 only?"
impact: medium
impact_note: "saturated 16×16 accumulate"
---
# U-0182 — MAC.W saturation and MACH bit 0 on SH-2

- System: `32x`
- Component: SH-2 MAC
- Impact: **medium** — any saturated 16×16 accumulate, including DSP-style 32X inner loops that leave S set
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

When `MAC.W` overflows with SR.S = 1, does the SH-2 set MACH bit 0, or does it leave MACH unchanged?

## Why it matters

The saturated result in MACL is specified. The MACH side effect is not. A caller that uses MACH bit 0 as a sticky overflow flag, or that expects `CLRMAC` to be the only writer of MACH around a saturated loop, will disagree with the other reading by one bit. The rest of the 64-bit accumulator is not in play: with S = 1 only MACL is enabled.

## What the references say

- **Hitachi SH-1/SH-2 programming manual, §6.31 prose** — "If an overflow occurs, the LSB of the MACH register is set to 1." The same paragraph limits the saturated result to H'80000000..H'7FFFFFFF (`official` as printed prose).
- **Same section, operation listing** — the `MACH |= 1` lines are annotated "For SH-1 CPU … not needed for SH-2 CPU" (`official` that the listing says this). The two passages disagree. The SH-1-only MAC section (§6.30) describes the 42-bit accumulator and is not the SH-2 rule.
- **docs/research/sh2-deep-dive.md, §3.7** — the Belmont audit says the MAME interpreter matches SH-2 `MAC.W` results. That audit was not re-run here, and it does not quote the MACH bit (`single-source`, not a settlement).

## How it could be settled

On silicon, preload an even MACH and MACL = H'7FFFFFFF, set S, execute `MAC.W` of `+1 × +1`, and read both halves. Repeat from MACL = H'80000000 with a negative product. A logic analyser is not required. The same program distinguishes a sticky bit from a bit that is set only on the overflowing instruction.

## Current implementation choice

The current choice is implemented in `crates/top-sh7604/src/isa.rs` (`IsaHypotheses::macw_overflow_flag`). The 32X selects it in `crates/top-core/src/x32/pair.rs` (`CONFIG`).
