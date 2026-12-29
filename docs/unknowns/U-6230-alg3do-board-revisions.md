---
system: arcade
component: "ALG 3DO board revisions and clocks"
question: "Which 3DO mainboard revisions, ASIC steppings, and oscillator tolerances shipped inside ALG 3DO arcade cabinets?"
impact: medium
impact_note: "may affect subtle timing, Anvil vs Green decode, and clock drift"
filed_from: "[ALG 3DO arcade research](../research/tdo-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6230 — ALG 3DO board revisions, ASIC markings, and clock tolerances

## Question

Which exact Panasonic 3DO mainboard revisions (early FZ-1 vs later FZ-1/FZ-10), MADAM/CLIO silicon steppings (Green vs Preen vs Anvil), and oscillator frequencies/tolerances shipped in *Shootout at Old Tucson*, *Orbatak*, and any ALG 3DO arcade conversion kits?

## Why it matters

Retail 3DO boards vary in `MSYSBits` behavior, `ROM2` decode (Green `ADBIO` vs Anvil `0x0380_0000`), and NTSC video clock generation. Knowing which revisions shipped in ALG cabinets determines whether the arcade driver only needs discrete Green silicon or multiple ASIC profiles.

## What the references say

- **Dragon's Lair Project** (`single-source`, secondary) — states ALG 3DO cabinets housed modified consumer Panasonic 3DO units paired with a Coyote interface board and heavy-duty CD-ROM spindle motors, without recording motherboard part numbers or ASIC markings.
- **TopEmu retail 3DO spec** (`crates/top-machine-tdo/src/board.rs:1-45`) — documents discrete Green (`MN7A020UDA` / `MN7A021UDB`), Preen, and Anvil (`00745-004-02`) across consumer profiles.

## How it could be settled

Inspect surviving *Shootout at Old Tucson* and *Orbatak* cabinets/PCBs to photograph motherboard part numbers, MADAM/CLIO markings, and oscillator cans, and measure S-clock/video/audio ratios.

## Current implementation choice

No driver yet. Plan assumes stock NTSC discrete Green FZ-1 silicon (`264_600_000_000 Hz` grid) until PCB surveys confirm otherwise.
