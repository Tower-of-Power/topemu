---
system: a2600
component: cartridge
question: "What write-pulse delay bits (D7–D5 of RIOT RAM $80) does the real loader calibrate against our write model?"
impact: low
impact_note: "$80 is guest-visible at the handoff; the field has no other effect in the mapper."
filed_from: "Supercharger finished-load contract ([`top-a2600` cartridge specification](../../crates/top-a2600/src/cart/mod.rs), note 20, issue #1145) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3102 — Write-pulse delay bits the loader calibrates

- System — `a2600`
- Impact — low
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`, note 20), M-A26 epic #317, issue #1098

## Question

On the first load the BIOS calibrates D7–D5 of the control byte (the write pulse delay) with its power-on RAM test and keeps the result in RIOT RAM $80. What value does the real loader leave there against our five-address-change write model, and does a game ever read it?

## Why it matters

$80 is a guest-visible byte at the handoff, and the hold register holds the same value. The delay field is stored by our mapper and has no other effect (U-1440). The fast load has to put the value the real loader would, or a title that copies, compares or displays $80 differs.

## What the references say

The loader tries delay values from the smallest upwards until a RAM test passes, then from the largest downwards until a second test passes, and keeps their midpoint masked to D7–D5 (medium, \[19]). The result is a property of the board's write-pulse timing, so it depends on the hardware, not on the tape. Starpath's notes say the header's own D7–D5 should be zero so that the loader chooses the setting (\[17], official). No emulator models the calibration. Stella and MAME ignore the field (high, \[5]\[8]). Gopher2600 stores it and does not use it (`registers.go:50–56`, \[7]). Its sound-load capture masks the control byte to its low four bits (`soundload.go:270`), so it cannot show D4 or the delay either (\[7], medium).

## How it could be settled

Run the real loader on our mapper (media-gated) and read $80 at the handoff. Because the mapper counts address changes and ignores the delay field, the result should be a constant for the NTSC BIOS. A hardware capture of the write-pulse timing would say what the physical value is, and is queued in `HARDWARE-LAB-QUEUE.md` only if a title is found to read it.

## Current implementation choice

Settled in issue #1098. The real NTSC loader leaves `$60` in D7–D5 of `$80` on every first load tried, whatever the load, so it is a constant of the board and our write model. `FIRST_LOAD_DELAY` of `top_a2600::cart::fastload` is `$60` and the differential test asserts `$80` whole. A multi-load keeps D7–D5 of `$80` as the guest left them on entry (zero in the test programs) and the real loader does too. Whether the physical board would calibrate the same value stays open: a hardware capture would say, and no title is known to read it.
