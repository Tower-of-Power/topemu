---
system: all
component: "Bus cycle / reset"
question: "If a master is reset between bus grant and effect, does the target still complete the cycle?"
impact: medium
impact_note: "a granted cycle whose master is reset mid-way"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0123 — Reset of a master between bus grant and effect

- System: `all`
- Component: Bus cycle / reset
- Impact: **medium** — a granted cycle whose master is reset mid-way
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

When a bus cycle's master is reset after the bus has been granted and before the effect edge, does the target still take the write or return the read, and how finely does the reset abort work that has already started inside a step?

## Why it matters

The scheduler has to keep other masters' bounds stable, so it currently refuses to shorten a cycle that has already been granted. That occupancy rule can be right while the target rule is wrong: the write might be suppressed, or it might land, on real silicon. A savestate cut in that window has to restore one of those two and must not invent a third. The effect edge itself is [U-0120](U-0120-all-bus-effect-edge.md).

## What the references say

- **docs/adr/0002-timebase-and-scheduling.md §4.3** — *Posted* is cancelled by a reset of its master, with no trace. *Granted, open* (no scheduled effect yet) is cancelled only by that reset; the bus is released at the first edge of the master's clock strictly after the reset, and the target is unchanged. *Granted with a scheduled effect* is irrevocable in the model: occupancy through `end` stands, the effect is applied, and the result is then discarded. "This is `placeholder`: what a real bus and target do when the cycle's master is reset between grant and effect is an unknown to file." A spec may suppress the effect. It may not shorten committed occupancy. Confidence: the occupancy floor is a design rule. The target's behaviour is `unknown`.
- **Same ADR, §6** — An asynchronous reset acts at the receiver's first stop point strictly after the change, and cancels a Posted request or an open wait at the first edge of the receiver's clock strictly after it. "How finely a reset aborts work inside a step is a spec item."
- **Same ADR, §14** — Files both the target question and the in-step abort question together.

## How it could be settled

A self-measuring ROM that starts a bus cycle with a visible side effect (a VDP data write, a Z80 bank write) and is reset by the other CPU, or by the `RESET` instruction where [U-0086](U-0086-md-68k-reset-instruction-peripherals.md) says the pin actually moves, at a swept offset between request and the write strobe. Store whether the target changed. A logic analyser on the strobe versus the reset pin is the confirming capture. Repeat per bus (68000, Z80 bank, sub-CPU, SH-2).

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

ADR interim (`docs/adr/0002-timebase-and-scheduling.md` §4.3): a granted cycle with a scheduled effect still occupies the bus until `end`, the effect is applied, and the master's result is discarded. A spec may suppress the effect. It may not shorten the occupancy. The target rule is a placeholder.
