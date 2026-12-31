---
system: arcade
component: "NAOMI filter board SW1"
question: "What do switches 2 to 4 of SW1 on the NAOMI filter board select, and which level does an open switch give on the MIE port?"
impact: medium
impact_note: "The firmware and a few games can read these switches at boot"
filed_from: "[NAOMI hardware research](../research/naomi/README.md) (issue #5199)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5865 — NAOMI SW1 switches 2 to 4

## Question

The filter board has four switches, and the `315-6146` MIE reads them on bits 0
to 3 of its port 5. Switch 1 selects the monitor.

1. Which level does an open switch give on bits 1 to 3?
2. What do switches 2 to 4 select, and which programs read them?

## Why it matters

The firmware gets the port in the reply to a Maple request. With the wrong
level it sees three closed switches on a cabinet that has them all open.

## What the references say

Each source is `single-source`. The revisions are the
[pinned references](../research/naomi/README.md#references).

- MAME `src/mame/sega/naomi.cpp:1596–1608` gives a `1` for each switch that is
  off, and names switches 2 to 4 unknown. Switch 1 gives `1` for 31 kHz.
- Flycast `core/hw/maple/maple_jvs.cpp:1994–2010` answers with a fixed value.
  Bits 0 and 3 are `1`. Bits 1 and 2 are `0`, except in the slave cabinets of
  one linked game, where one of the two is `1`.

So the references agree on bits 0 and 3 and disagree on bits 1 and 2.

## How it could be settled

Read the MIE panel reply on a board with all switches off, and then with one
switch on at a time. A schematic of the filter board also answers the first
part.

## Current implementation choice

An open switch gives `1` on all four bits, because the four switches are one
part on one port and switch 1 works that way. By default all four are off:
31 kHz, and `1` on bits 1 to 3.
