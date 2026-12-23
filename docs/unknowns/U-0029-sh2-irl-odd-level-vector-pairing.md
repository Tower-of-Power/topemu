---
system: 32x
component: "SH-2 interrupts (IRL)"
question: "Do odd IRL levels pair as vector = 64 + (level >> 1), as the surviving printed cells suggest, for levels 3, 5, 9, 11, 13 and 15?"
impact: low
impact_note: "32X uses only even levels 14/12/10/8/6"
---
# U-0029 — IRL odd-level auto-vector pairing in the printed tables

- System: `32x`
- Component: SH-2 interrupts (IRL)
- Impact: **low** — 32X uses only even levels 14/12/10/8/6
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Do odd IRL levels pair as vector = 64 + (level >> 1), as the surviving printed cells suggest, for levels 3, 5, 9, 11, 13 and 15?

## Why it matters

The 32X levels are explicitly numbered, so Tower of Power does not need the odd rows today. A complete SH7604 spec (and any Saturn-shared code) does; the extracted tables are column-damaged with blank neighbour cells.

## What the references say

- **docs/research/sh2-deep-dive.md, §4.2 and §9 item 4** — union of numbered cells fits `vector = 64 + (level >> 1)` for every level 1-15; Table 4.3 prints evens plus level 1, Tables 5.3/5.4 print odds; jgenesis uses the same formula (agreement, not independent measurement) (`official` for printed cells; pairing inference `unknown` until the PDF page is confirmed).

## How it could be settled

Document route only at first: read the undamaged PDF page (printed pp.67-68, Table 4.3; Table 5.3) and confirm the blank cells. Hardware route (only if the page stays ambiguous): a test fixture driving IRL3-IRL0 pins on a Saturn-class or 32X board is impractical without pin access; do not schedule a console ROM for this — it cannot drive IRL pins. Lab entry is for pin-fixture measurement only.

## Current implementation choice

The current choice is implemented in `crates/top-sh7604/src/master.rs` (`Config::odd_vectors`). The 32X selects it in `crates/top-core/src/x32/pair.rs` (`CONFIG`).
