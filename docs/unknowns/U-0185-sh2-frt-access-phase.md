---
system: 32x
component: "SH-2 FRT"
question: "FRT register access cost and timer-drive phase"
impact: low
impact_note: "FRT polling loops and timer-compare interrupt timing to a few clocks; Sega's initialization leaves the FRT interrupt off"
---
# U-0185 — FRT register access cost and timer-drive phase

- System: `32x`
- Component: SH-2 FRT (on-chip free-running timer)
- Impact: **low** — FRT polling loops and timer-compare interrupt timing to a few clocks; Sega's initialization leaves the FRT interrupt off
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

How many CPU clocks does an access to an FRT register (FFFFFE10–FFFFFE19) take, and what is the phase of the FRT's φ/4 timer-drive clock relative to the CPU clock? The same phase decides at which CPU clock FRC changes after a prescaler edge and at which clock within an access a read samples FRC.

## Why it matters

The final ADR-0004 §6.3 lockstep (2026-11-30, `docs/research/sh2-lockstep-report.md`) found the two SH-2 models one clock apart on every FRT access (the fold 10, the reference 11). Their compare-interrupt entries were also tens of clocks apart. The FRT write and compare rules are now settled (S-SH2 "Rulings from the final lockstep"). The access cost and the phase are not. Every FRT program depends on them, as does any code that times itself with FRC reads.

## What the references say

- **Hitachi SH7604 hardware manual, §11.7 item 1** — FRC operates on the timer-drive clock (φ/4), whose cycle is four system clocks. A CPU access makes the FRT assert WAIT, so the number of access cycles varies between 3 and 12 (`official`, range only).
- **Hitachi SH7604 hardware manual, figs. 11.4 and 11.14–11.16** — FRC changes on a timer-drive edge one drive period after the divided internal clock's falling edge. A write takes effect at the end of its internal write strobe (`official` drawings without CPU-clock numbers).
- **Sega Technical Bulletin 32 / 32XDK "SH2 on the 32X" (research §7.3)** — FRT, WDT and SCI accesses take 11 clocks, INTC/CCR/SBYCR 4, and BSC/DMAC/DIVU/UBC at least 3. The value can include waiting for the peer to release the bus (`single-source`).

## How it could be settled

A self-measuring ROM, run on both CPUs. Read FRC in a tight cached loop with φ/8 selected and record the deltas between successive reads. Then time 1,000 back-to-back FRC reads and 1,000 TIER writes with a peer CPU polling COMM. Sweeping a 1-clock NOP pad before the loop maps the 3–12 range against the timer-drive phase. A logic analyser on CKIO and WAIT would give the phase directly.

## Current implementation choice

The stage reference (`top-sh2-reference`) charges 11 states for an FRT access and 4 for INTC/CCR. It aligns its prescaler to the fold's power-on and samples reads at the access's first clock. Writes take effect at the access's end. No hack is registered: these are default readings, and the SH7604 module headers name them.
