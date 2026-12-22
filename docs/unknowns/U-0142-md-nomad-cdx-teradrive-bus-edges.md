---
system: md
component: "Compact and hybrid boards"
question: "How do Nomad, CDX/Multi-Mega and the Teradrive mode switch differ from the stock tower map?"
impact: medium
impact_note: boot window and version before the game runs
---
# U-0142 — Nomad, CDX/Multi-Mega and Teradrive bus edges

- System: `md`
- Component: Compact and hybrid board decode
- Impact: **medium** — boot window, version straps and the Teradrive bus switch are visible before any game runs
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Do Nomad and CDX/Multi-Mega differ from the ASIC family they are usually grouped with in float policy, /DTACK, version straps, or which window wins at boot? On a Teradrive, what are the grant, acknowledge and restart edges of the mode switch at `$AE0000`, and which quadrant is the cartridge, the expansion and the PC at each step?

## Why it matters

A stock-MD baseline that is right for a VA6 tower is the wrong machine if a compact board acknowledges a hole, or if the Teradrive’s `$A14000` gate is treated as Mega Drive TMSS. The bus spec keeps those machines as explicit overrides. It does not invent their edges.

## What the references say

- **SEGAChips Models inventory** — Names the ASIC set per board, including Nomad and CDX. Confidence: `single-source` where an entry has no board photo or schematic. An inventory is not a timing capture.
- **Mask of Destiny, Teradrive hardware notes** — Version register reads 0. `$A14000` gates 286 access rather than acting as MD TMSS. Quadrants route to cartridge, expansion or the PC. `$AE0000–$AE0003` is the bus switch, `$AF0000–$AFFFFF` is PC I/O, and `$B00000–$BFFFFF` is PC memory. Z80 RAM is described as 16 KiB and VRAM as 128 KiB, and the 68000 can run at 10 MHz. Confidence: `single-source` for the compiled map. The notes do not time the switch’s grant and restart edges.
- **../../crates/top-core/src/md/board.rs** — Bare-board holes stay open waits until an add-on or this class of board supplies a responder. Teradrive is not folded into the TMSS or version-register baseline.
- **archived project notes question 1579** — Reported no extra board-tagged traces that close this question. That absence is not a measurement.

## How it could be settled

Boot the same cartridge on a recorded Nomad, a recorded CDX or Multi-Mega, and a tower of the ASIC family those units are grouped with. Read the version register, probe `$800000`, `$A10020` and `$A14000`, and store the results plus whether the machine hung. On a Teradrive, toggle the bus switch under a logic analyser on the 68000 `/BG`, `/DTACK` and the PC-side grant, and record which quadrant responds before and after the switch. Save the board and ASIC numbers with the trace.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

The bus spec’s interim is the stock 16-bit tower map. Nomad, CDX/Multi-Mega and Teradrive stay named overrides with unsettled edges, not silent aliases of a VA6.
