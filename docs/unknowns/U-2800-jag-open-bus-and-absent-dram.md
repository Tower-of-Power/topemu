---
system: jaguar
component: "Memory decode"
question: "Which byte values and acknowledges appear on reads from unpopulated DRAM and undriven board addresses?"
impact: medium
impact_note: "consistent CPU and coprocessor results in empty apertures."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2800 — Board open bus and absent DRAM

- System — `jaguar`
- Impact — medium
- Source and contract — [Jaguar system specification](../../crates/top-core/src/jag/mod.rs), S-JAG-SYS #537

## Question

Which byte values and acknowledges appear on reads from unpopulated DRAM and undriven board
addresses?

## Why it matters

This affects consistent CPU and coprocessor results in empty apertures.

## What the references say

[Atari Jaguar Technical Reference Manual, rev.
8](https://www.hillsoftware.com/files/atari/jaguar/jag_v8.pdf) pp. 9–11 gives the controller
apertures (official). [Virtual Jaguar libretro
v3.16.0](https://github.com/libretro/virtualjaguar-libretro/tree/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e)
has master-dependent read behavior. MAME models a DRAM mirror for CPU and coprocessor reads
and writes.

## How it could be settled

On identified retail boards, alternate known bus values before reading an empty aperture
from the 68000 and a coprocessor. Record byte, word and long results with chip selects and
acknowledge edges.

## Current implementation choice

Use the bus specification's Virtual Jaguar fallback where the board has no explicit
responder. See U-2815 for the DRAM-only cases.
