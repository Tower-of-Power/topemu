---
system: nes
component: "Mapper `552` (Taito `X1-017`) internal RAM"
question: "Is the first byte of each 1 KiB of the `X1-017` internal RAM writable in a console?"
impact: low
impact_note: "a game that keeps data in one of five bytes"
filed_from: "[Taito X1-017 specification](../../crates/top-cart/src/nes/tier2/x1_017.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3472 — Taito X1-017 first RAM cell of each 1 KiB

- System — `nes`
- Impact — low

## Question

Are the cells `$6000`, `$6400`, `$6800`, `$6C00` and `$7000` normal RAM when a console drives the bus?

## Why it matters

If they are not, software that stores data there reads something else, and a save file taken from a
cartridge differs from ours in those five bytes.

## What the references say

- The [measurements in NESdev forum topic 19724](https://forums.nesdev.org/viewtopic.php?t=19724), post `246687`, were made on one chip with a cartridge reader, not with a console. The five
  cells could not be written. Each one returned the last value that was read or written in its own 1 KiB
  block. The same post shows that the write timing of the reader matters. `hw-measured`, one chip, on
  the reader only.
- The [NESdev wiki page for the X1-017](https://www.nesdev.org/wiki/Taito_X1-017) (revision `24125`) describes 5 KiB of RAM and does not mention these cells. `single-source`.

## How it could be settled

Run a test program on a console with a real `X1-017` cartridge. Write different values to the first
two bytes of each 1 KiB block, read another byte of the block, then read the first byte.

## Current implementation choice

All 5120 bytes are normal RAM.
