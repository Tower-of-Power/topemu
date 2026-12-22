---
system: mcd
component: "Reset wiring"
question: "Does the MD front-panel reset touch the Mega CD side (Sub, gate array, drive, PCM, vector latch)? G/B say no, A says yes."
impact: medium
impact_note: "what survives a reset in Mode 2"
filed_from: "Mega CD disc-boot spec (`crates/top-core/src/mcd/mod.rs`) on 2026-12-10"
---
# U-0550 — What the MD front-panel reset does to the Mega CD side

- System: `mcd`
- Component: Reset wiring between Mega Drive and Mega CD
- Impact: **medium** — what survives a reset in Mode 2 (Sub program, PRG/Word RAM, drive, PCM, vector latch)
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

When the Mega Drive's front-panel reset (`/VRES`) is pressed with a Mega CD attached, does the gate array, Sub CPU, drive, CDC, PCM or stamp ASIC see a reset? Does any state the Sub-side software can observe change?

## Why it matters

In Mode 2 the BIOS restarts at `$000000` after a reset and re-initializes the Sub through the normal protocol. If the CD side also resets, that protocol starts from a cold Sub. If it does not, a running Sub program and half-finished CDC or graphics work are still there. Games with an in-game reset combination, and the owner's "reset returns to the logo" acceptance check, see the difference.

## What the references say

- **Mega-CD Hardware Manual** (`official`) — Documents power-on initial register values and the Main forced gate-array reset sequence (`crates/top-core/src/mcd/gate.rs` §3). No legible page in the inspected copy says what `/VRES` does to the CD unit.
- **G `genesis.c:276–282`** — Resets CD hardware only on hard reset, with a comment that FRES is asserted only at power-on.
- **B `genesis.c:2106–2121`** — Soft reset resets the 68000, Z80 and YM2612. It does not touch the Sega CD context.
- **A `mcd.cpp:207–227`** — `power(reset=true)` resets the Sub CPU, IO registers, CDC, timer, GPU, PCM and drive. It keeps only the level-4 vector latch.

G and B agree (`consensus`) against A.

## How it could be settled

On a Model 1 and a Model 2: a Mode 1 test cartridge starts a Sub loop that increments a PRG-RAM counter and publishes it through a status mailbox, and starts a CDC transfer and a timer. Press reset. The cartridge's reset handler reads the mailbox, SRES/SBRQ, the timer and the counter before touching any CD register. A logic-analyser capture of the Sub `/RESET` pin during the button press settles it directly.

## Current implementation choice

Spec [`crates/top-core/src/mcd/mod.rs` §4](../../crates/top-core/src/mcd/mod.rs) adopts the G/B consensus: the front-panel reset resets the MD side only. No code yet. No hack is registered.
