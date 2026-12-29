---
system: arcade
component: "Super Famicom Box joypad bridge ($83–$87)"
question: "How does the HD64180 joypad bridge ($83–$87) clock, invert, swap and raise INT1 in automatic vs manual modes?"
impact: high
impact_note: "ATROM reuses $84–$87 for fast data transfers and KROM sniffs L+R+Select+Start for soft-reset."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6203 — Super Famicom Box joypad bridge ($83–$87)

## Question

How does the `SFC-Box` hardware controller bridge at `HD64180` ports
`$83–$87` operate in automatic (`$83.W.3=0`) versus manual (`$83.W.3=1`) mode,
what does the swap bit (`$83.W.4`) affect, what triggers `INT1` (`$81.R.6`,
acked by `$81.W.3`), and what drives the shift clock in each mode?

## Why it matters

Beyond forwarding two SNES pads and sniffing `L+R+Select+Start` (soft-reset)
or injecting demo inputs, `KROM1` and `ATROM` repurpose `$84–$87` as a fast
bulk serial link that bypasses the slower `WRIO`/`RDIO` bit-bang protocol.

## What the references say

- `single-source` (MAME `sfcbox.cpp:241–290`): leaves `$83.R` returning `0xFF`,
  `$83.W` empty, and `$84–$87` commented out.
- `single-source` (`fullsnes.htm:24249–24289`): documents active-low inverted
  bits vs SNES, MSB-first layout (`$84`/`$86` MSB, `$85`/`$87` LSB), ready flags
  in `$83.R[1:0]`, manual strobe/clock in `$83.W[2:0]`, manual/auto switch
  `$83.W.3`, swap bit `$83.W.4`, and notes exact `INT1` trigger and swap
  domain remain unconfirmed.

## How it could be settled

Probe `CC 0871-104` pad signals, `5A22` `$4016`/`$4017` lines, `HD64180`
`/INT1` and ports `$83–$87` during `ATROM` menu boot, demo playback and
`L+R+Select+Start` soft-reset.

## Current implementation choice

No SFC Box driver yet. Implement `$83–$87` as a dedicated bridge device with
explicit active-low inversion and MSB-first shift registers, tracking `INT1`
and swap polarity as provisional.
