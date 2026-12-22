---
system: md
component: "TopSound standalone"
question: "Does the H32 title screen affect the Z80 ROM-window or VBlank timing?"
impact: high
impact_note: "sets the standalone ROM hardware timing envelope"
filed_from: "[M14 music editor](../adr/0018-music-editor.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0924 — TopSound timing with the standalone title screen

- System — `md`
- Impact — high — determines the standalone ROM's hardware timing envelope
- Source keys and contract — [TopSound driver](../specs/music/topsound-driver.md)

## Question

With the H32 title screen enabled, do Z80 ROM-window accesses and VBlank
interrupt sampling preserve the standalone schedule on NTSC and PAL boards?

## Why it matters

The feasibility measurements used forced blank. Additional wait states
with the screen active could shift the DAC sample strobes or exhaust the
margin before the next interrupt on a dense tick.

## What the references say

The standalone cartridge [L2 test](../../crates/top-core/tests/md_music_l2.rs)
checks effect-time strobes and PCM in TopEmu with Exact tables
(`single-source`). The timing is unmeasured on real boards.

## How it could be settled

Capture the Z80 interrupt, ROM reads and chip strobes on named early NTSC
and TMSS PAL revisions. Compare active display and forced blank on the same
board, including a dense tick and the DAC bank transition.

## Current implementation choice

Initialize the title screen before releasing the Z80. Leave the 68000
stopped for the entire song and balance the player's interrupt-to-HALT cycle
count to preserve the interrupt sampling phase across ticks.
