---
system: 32x
component: "Z80 with 32X attached"
question: "Mechanism of the documented Z80-write lock-up and the post-PSG phantom adapter access"
impact: medium
impact_note: "banked Z80 drivers"
---
# U-0206 — Z80 writes into 32X windows and the post-PSG phantom adapter access

- System: `32x`
- Component: Z80 bank window with the 32X attached
- Impact: **medium** — sound drivers that bank into 68000 space are common on 32X titles
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

1. Sega documents that a Z80 write to $840000–$9FFFFF or $A15100–$A153FF locks up the 68000 on target 2.0B and later (retail-class) hardware. What is the mechanism (no DTACK, bus held, adapter state machine stuck), does it recover, and does the write land?
2. After a Z80 PSG access, the MD bank output briefly presents the current bank to the 68000 side. If the bank lies in $000000–$3FFFFF or $840000–$9FFFFF, the adapter can treat this as an access: how long is the window, what data reaches the 68000, and which 32X registers can be corrupted?

## Why it matters

A core that treats Z80 bank writes into the adapter as ordinary cycles will run software that hangs on hardware, and will miss a hardware hazard that Sega says varies between consoles. Related: [U-0053](U-0053-x32-z80-busreq-through-32x.md) covers BUSREQ with the adapter.

## What the references say

- **32X Technical Information MAR-41-R8, item 15** — Z80 access to the 68000 area locked up target 2.0A; on 2.0B, 2.1 "and their products" Z80 writes to the ranges above lock up the 68000; reads are allowed (`official`).
- **Same document, item 22** — the post-PSG bank glitch and possible register damage; frequency varies between individual consoles (`official`).
- **MAR-32-R4 Table 4.1 (p. 73)** — 32X registers marked Z80-accessible (`official`).
- No inspected emulator (ares, jgenesis, PicoDrive, S32X_MiSTer) models either hazard (reviewer inspection, `unknown` for mechanism).

## How it could be settled

Z80 probe ROM with a 68000 heartbeat in work RAM: perform single Z80 byte writes to each range and record whether and when the heartbeat stops, whether a reset recovers, and whether the target changed. For item 2, bank the Z80 into each range, hammer PSG writes and log adapter register checksums and 68000 read anomalies across many frames and several consoles.

## Current implementation choice

A hazardous bank write retains the existing open bridge grant. A synthetic 68000 heartbeat in work RAM stops, and Inspect reports the originating Z80 grant. A PSG write with a hazardous bank reports the bank at the PSG effect. The physical lock-up and any subsequent phantom transaction still need measurement.
