---
system: arcade
component: "Vs. Tengen and Namco protection ASICs"
question: "What are the complete address decode masks, power-on/reset states, and out-of-sequence read behaviours of the RBI Baseball, TKO Boxing, and Super Xevious protection chips?"
impact: medium
impact_note: "anti-piracy check edge cases and diagnostic probing on protected Vs. daughterboards"
filed_from: "[NES-based arcade boards hardware research](../research/nes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6174 — Tengen and Namco Vs. protection ASIC state machines

## Question

For the three Vs. System protection sub-boards mapped in `$5000–$5FFF`
(*Vs. Atari R.B.I. Baseball* `$5E00/$5E01`, *Vs. TKO Boxing* `$5E00/$5E01`, and
*Vs. Super Xevious* `$54FF/$5678/$578F/$5567`):
1. What are their exact address decode masks (do mirrors across `$5000–$5FFF`
   respond or return open bus)?
2. Does a warm reset clear their internal counters/latches, and what do reads
   return before the first reset strobe or after wrapping past the nominal
   sequence length?

## Why it matters

Commercial games only exercise the happy-path check sequence, but a clean-room
hardware model should not rely on incomplete behavioural stubs that break under
arbitrary diagnostic reads or warm resets.

## What the references say

NESdev (`N6`), MAME (`M1`), and Mesen2 (`E1`) agree (`consensus`) on the
check sequences exercised by the three retail games (`$5E00` reset / `$5E01`
sequential read for RBI Baseball and TKO Boxing; four-address handshake for
Super Xevious), but disagree or remain silent on address mirroring, warm-reset
clearing, and wrap-around behaviour (`single-source`).

## How it could be settled

Dump/trace the PAL/PLD equations or run an exhaustive `$5000–$5FFF` sweep test
ROM against original *Vs. Atari R.B.I. Baseball*, *Vs. TKO Boxing*, and
*Vs. Super Xevious* daughterboards.

## Current implementation choice

No driver yet. Plan implements the documented `consensus` state machines at
exact decoded addresses with zero-initialized counters on power-on and reset,
documenting untested mirrors as provisional.
