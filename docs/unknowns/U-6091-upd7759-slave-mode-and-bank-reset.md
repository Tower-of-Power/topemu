---
system: arcade
component: "NEC uPD7759 slave mode and ROM banking"
question: "How do uPD7759 slave-mode FIFO/DRQ pacing, mid-playback /MD changes, and external bank switches without /RESET behave?"
impact: medium
impact_note: "cross-system reuse on System 16B, System 18, and Sega Pico"
filed_from: "[Sega Mega Drive-based arcade boards hardware research](../research/md-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6091 — NEC µPD7759 slave-mode FIFO pacing, /MD switching, and ROM-bank header caching

## Question

In slave mode (`MD = 0`), what is the internal FIFO depth and `/DRQ` clock pacing of the NEC µPD7759 (including how `0xFF` start/end framing and `0x00` terminators interact), can `MD` change dynamically without a `/RESET`, and which ROM header bytes are cached at power-on/reset versus re-read on every standalone phrase start?

## Why it matters

System C2 uses standalone mode with external bank switching via `315-5296` Port H (`A18:A17`) and `CNT1` (`/RESET`), while Sega System 16B and Sega Pico drive the µPD7759 in slave mode. Getting both modes right in `crates/top-upd7759` prevents divergent chip forks across TopEmu families.

## What the references say

MAME `upd7759.cpp` (`7713cf7196a5f412c206117ce2c0d01320e5379f`, lines 72–108, 390–475, 636–662, `single-source`) notes that slave-mode clock speed is unknown (commenting on 40 kHz vs 80 kHz crashing *Altered Beast* on System 16B), notes uncertainty about `0xFF` vs `0x00` termination and on-the-fly `MD` switching, and observes that standalone games reset the chip after bank switching because part of the ROM header appears to be read at startup (though MAME re-reads `read_byte(0)` on every phrase start).

## How it could be settled

Test a real µPD7759 in slave mode with controlled `/DRQ` handshakes and test standalone mode by toggling external upper ROM address lines without pulsing `/RESET`.

## Current implementation choice

No `top-upd7759` crate yet. Support both standalone (`Rom` trait) and slave (`MD = 0` + `/DRQ` callback) modes in `top-upd7759` following MAME's state transitions, and document bank-switch reset expectations clearly.
