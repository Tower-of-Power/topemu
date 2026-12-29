---
system: arcade
component: "NSS Z80 NMI and VSync"
question: "Which signal drives the NSS Z80 /NMI line and port $00.R bit 6 VSync flag, and what is its exact edge and duration?"
impact: high
impact_note: "Menu animation, credit timers, coin-counter pulse widths and joypad watchdog cadence depend on NMI rate."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6190 — NSS Z80 NMI and VSync

## Question

Which signal drives the NSS Z80 `/NMI` line and port `$00.R` bit 6 (`VSync`
flag), and what is its exact active edge, polarity and pulse duration?

## Why it matters

The Z80 supervisor drives game selection, OSD blinking, coin-counter pulses
(documented as ~4 frames high, ≥3 frames low) and the SNES joypad watchdog
from `/NMI` and the port `$00.R` bit 6 poll loop. Wrong phase or rate alters
countdown timers and menu responsiveness.

## What the references say

- `single-source` (MAME `nss.cpp:749–753,803`): triggers Z80 `NMI` on SNES
  `screen_vblank` when `port 00h.W` bit 0 is set, and feeds `m_screen->vblank()`
  into `port 00h.R` bit 6 (with a `TODO` questioning whether it actually comes
  from SNES video).
- `single-source` (`fullsnes.htm:23107–23109,23133`): notes the `/NMI` source
  is unknown (SNES VBlank/VSync, M50458 OSD sync, or a timer divider) and
  describes `port 00h.R` bit 6 as active-low `VSync` (~3 scanlines) from an
  unconfirmed source.

## How it could be settled

Probe Z80 pin `/NMI`, `IC46` (`74LS540`) bit 6 input, S-PPU2 sync and M50458
sync simultaneously on an `NSS-01-CPU` PCB with a logic analyzer, including
while the SNES CPU/PPU are held in reset.

## Current implementation choice

No NSS driver yet. Model `/NMI` from SNES VBlank gated by `port 00h.W` bit 0
(provisional MAME choice) and note the active-low polarity discrepancy.
