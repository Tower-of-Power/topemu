---
system: arcade
component: "Orbatak PBUS controls (0xC0 pod and 0x49 trackballs)"
question: "What are Orbatak's physical PBUS pod order, trackball axis sign polarity vs retail 3DO Mouse, and 0xC0 outgoing byte semantics?"
impact: medium
impact_note: "may invert player trackball direction or miss cabinet lamp outputs"
filed_from: "[ALG 3DO arcade research](../research/tdo-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6238 — *Orbatak* `0xC0` pod ordering, trackball polarity, and outgoing bits

## Question

On a real *Orbatak* cabinet, what is the physical PBUS order of the super-extended arcade button pod (`0xC0`) and the two trackballs (`0x49`), are the trackballs' signed 10-bit X/Y delta signs inverted relative to the retail Panasonic 3DO Mouse (`FZ-JM1`, cross-ref [`U-1073`](U-1073-tdo-flightstick-mouse-arcade-edges.md)), and what (if anything) do the `0xC0` pod's 8 outgoing bits and `0x49` 2 outgoing bits drive?

## Why it matters

Inverted X/Y axes reverse ball control in *Orbatak*, and unmapped outgoing bits would omit start lamps or LED feedback if wired.

## What the references say

- **Opera libretro** (`crates/top-machine-tdo/src/pbus.rs:564-567`, `single-source (Opera)`) — appends the `0xC0` pod **after** the two `0x49` trackballs (11 payload bytes total).
- **MAME `src/mame/misc/3do.cpp`** (`crates/top-machine-tdo/src/pbus.rs:565-566,590-593`, `single-source (MAME)`) — places `0xC0` **first** and comments that retail mouse axis signs may be reversed relative to *Orbatak*'s trackballs.
- **Portfolio OS** (`crates/top-machine-tdo/src/pbus.rs:578-589`, `official (vendor source)`) — confirms Y precedes X in the 4-byte `0x49` wire stream.

## How it could be settled

Capture raw incoming and outgoing PBUS frames from an authentic *Orbatak* cabinet while rolling each trackball in known directions and triggering lamps/test mode.

## Current implementation choice

No arcade driver yet. Existing `top-tdo/src/pbus_chain/devices.rs:224-230` implements both `Mouse` (`0x49`, clamped `-512..+511`, Y before X) and `ArcadePod` (`0xC0`, byte 2 `[Coin1, Coin2, Start2, Start1, Service]`).
