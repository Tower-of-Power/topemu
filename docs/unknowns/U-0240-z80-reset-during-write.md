---
system: md
component: "Z80 reset"
question: "Which bytes land, and which architectural updates survive, when a normal reset is recognized after a Z80 write strobe has already been asserted?"
impact: medium
impact_note: "a Z80 store that overlaps $A11200"
filed_from: "Z80 spec review (ZQ) on 2026-11-30"
---
# U-0240 — Z80 normal reset during an in-flight write

- System: `md`
- Component: Z80 reset
- Impact: **medium** — a Z80 store that overlaps `$A11200`, and any core that samples `/RESET` inside an instruction
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

When a normal reset is recognized after `/WR` or `/IORQ` of the current Z80 instruction has already been asserted, which bytes are written, and which of that instruction's architectural updates (registers, `WZ`, flags, `PC`) survive?

A pulse shorter than 3 T-states that meets setup and hold on a rising edge other than M1T2 alone is already a normal reset (`crates/top-z80/src/lib.rs` §1.2). The same write question applies to that short pulse. The classification of the pulse is not this unknown.

Special reset is not this unknown. `/RESET` low only at the rising edge of M1T2 lets the current instruction finish, including its writes, and clears `PC` only.

## Why it matters

The Mega Drive holds the Z80 in reset through `$A11200` for many T-states (§13 of the Z80 spec). That long pulse is a normal reset, so it is the software path. A sound driver or a test that writes Z80 RAM in the same window the 68000 asserts reset needs one answer for "did the byte land?" A savestate cut on that edge has to restore the same answer. The scheduler rule that a granted cycle keeps its occupancy is a different question ([U-0123](U-0123-all-reset-between-grant-and-effect.md)).

## What the references say

- **crates/top-z80/src/state.rs §1.2** — Zilog's "at least three clocks" is a setup guarantee, not an internal counter. A pulse that meets Z80A setup and hold (NMOS 60 ns / 0 ns, CMOS 60 ns / 10 ns) resets the CPU; a pulse that misses both does nothing. Normal reset clears `PC`, `I`, `R`, `IFF1`, `IFF2`, `Q` and IM, and leaves the other registers. Special reset (M1T2 only) completes the instruction and clears `PC` only. Tony Brewer, *Z80 Special Reset* (tests by Dave Stevenson on a modified MTX Plus+, Zilog / Mostek / SGS, NMOS and CMOS, 2014, revised through 2025), <https://github.com/redcode/Z80/wiki/Z80-Special-Reset>; U.S. patent 4,486,827. Those tests do not sample a normal reset after a write strobe has already been asserted. NEC was not in that set; an NEC special-reset gap, if a board ever has an NEC CPU, stays in [U-0094](U-0094-md-z80-silicon-variant-per-board.md). Confidence: the normal-versus-special split is `hw-measured` on those MTX CPUs and `official` for the patent's PC-only function. The in-flight write is `unknown`.
- **docs/adr/0002-timebase-and-scheduling.md §4.3** — A granted cycle with a scheduled effect stays occupied until `end`, the effect is applied, and the master's architectural result is discarded. The ADR calls that target rule a placeholder. Confidence: design rule for occupancy, `unknown` for the target. That is U-0123, not a Z80 measurement.
- **prior discussion** — The Z80 core drains the irrevocable effect once, drops the old action's architectural result, then enters reset. That is the ADR-0002 placeholder applied to this CPU. It is not hardware evidence.

## How it could be settled

Two different fixtures. Do not treat a pass on the first as an answer to the second.

1. **Long `$A11200` pulse, cartridge.** The self-measuring harness in `testroms/` (`make -C testroms`, 31 trials, TOPR record in cartridge SRAM, decoded by `tools/testrom_decode.py`) can start a Z80 store (`LD (nn),A` or `PUSH`) into Z80 RAM, then have the 68000 write `$A11200` after a swept delay, release reset, and record whether the sentinel byte changed. The 68000 store cannot time a 1 T or 2 T pulse. This probe answers only the Mega Drive software path: a long normal reset overlapping a Z80 write. No such ROM is in `testroms/` yet; this entry is the design, not a new ROM.
2. **Sub-3 T and the M1T2 window.** A pin fixture on the Z80 `/RESET` pin, with a logic analyser on `/WR`, `/MREQ` and the data bus. Drive a pulse that meets the 60 ns setup on a non-M1T2 edge while `/WR` is already low, and a separate M1T2-only pulse as the special-reset control (that control is already specified; it checks the fixture). NEC parts are out of this entry.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim: special reset is specified in §1.2 (the instruction finishes). A normal reset's interaction with a write strobe that has already been asserted is not specified. Do not treat the ADR-0002 §4.3 placeholder, or prior discussion's use of it, as the hardware result.
