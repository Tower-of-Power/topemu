---
system: 32x
component: "32X VDP register latch"
question: "At what master-clock offset after HBlank start does the 32X VDP latch its line settings: R4's printed 668, jgenesis's 608 (both \"76 dots\"), or HBlank end?"
impact: medium
impact_note: "writes in the 608–668 window change line assignment"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0270 — Exact master-clock point of the 32X VDP register latch after HBlank

- System: `32x`
- Component: 32X VDP register latch (bitmap mode, PRI, SFT and related line-latched settings)
- Impact: **medium** — a register write landing in the disputed 60-master-clock window is assigned to different lines, so mid-line mode/PRI/SFT changes near HBlank differ visibly
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

At what master-clock offset after the start of HBlank does the 32X VDP latch its line settings: 668 M clocks as printed in R4 Fig. 3.17, 608 M clocks as computed by jgenesis from the same "76 dots", or at HBlank end (860 M clocks) as ares models it? A write that completes between 608 and 668 M clocks after HBlank start affects the upcoming line under one reading and the following line under the other.

## Why it matters

[crates/top-core/src/x32/mod.rs](../../crates/top-core/src/x32/mod.rs) adopts the printed 668 M clocks as the nominal latch. Raster code that rewrites the bitmap mode, PRI or SFT registers during HBlank — the normal way to change layer behaviour per line — is timed against this point. A 60 M-clock error (about 1.12 µs NTSC, about 25.7 SH-2 clocks) moves the effect by one line for writes in that window and is large compared with the HBlank budget software plans around.

## What the references say

- **Sega 32X Hardware Manual MAR-32-R4, Fig. 3.17 (printed p. 56)** — "C: H Blank – latch 76 dot (668 Mck)", with the rule that a register set within interval C is valid at line n and after it at line n+1, and a warning to avoid overlap between the latch and a CPU register access (`official`). The printed M clocks are the direct statement.
- **Sega 32X Hardware Manual MAR-32-R4, Fig. 3.15 (printed p. 55)** — blank period 100 dot (860 Mck), display period 320 dot (2560 Mck), HBlank–VBlank 27 dot (224 Mck), HBlank–XHDISP 3 dot (24 Mck) (`official`). These pairs do not share one dots-to-M-clocks rate (8.6, 8.0, about 8.30 and 8.0 M clocks per dot), so "76 dot" cannot be converted to M clocks at a flat rate; the latch pair itself implies about 8.79 M clocks per dot.
- **ref: jgenesis@c00da91eaf406d7bef8775a498646b2e2db51d6c:backend/s32x-core/src/vdp.rs:36-38** — comment "VDP latches registers 76 dots after HBlank begins", computed as the HBlank-start offset plus 76 × 8 M clocks, i.e. 608 M clocks after its HBlank start and 252 M clocks before its HBlank end (`single-source`). Same dot count as R4, 60 M clocks earlier than R4's printed value.
- **ref: ares@1875ec6ec4942e162b1ac84ed482dc8d960ed69f:ares/md/m32x/** — mode latched at HBlank end as recorded in system.md's Raster phase divergence (860 M clocks after HBlank start), a third point; R4 p. 41 prose about reading when a horizontal return line is complete reads closer to this (`single-source` for the model).
- No hardware measurement of the latch edge was found in the sources inspected for R121 (R4 text extract, jgenesis source at the cited commit, system.md and its R-32X review). The divergence is therefore `unknown`, not settled by the manual's dot count alone.

## How it could be settled

Self-measuring ROM on real 32X hardware: during a known line, write a visibly distinct bitmap-mode/PRI/SFT change at a swept master-clock offset after HBlank start (offsets stepped across 608 and 668 M clocks, timed from a calibrated SH-2 FRT or MD HV-counter baseline with the sweep overhead measured and subtracted), and record which line first shows the new setting in save RAM, repeating per region (NTSC/PAL) and per register (mode, PRI, SFT separately, in case they do not share one latch). A logic-analyser capture of the MD/32X sync edges against the register-write strobe would give the same edge without relying on CPU timing loops. Results promote one reading to `hw-measured` and close this file.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour). The spec keeps R4's printed 668 M clocks as the nominal latch and records jgenesis's 608 M clocks and ares's HBlank-end latch as divergences; a write between 608 and 668 M clocks after HBlank start must not be asserted to either line until this is measured.
