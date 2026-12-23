---
system: md
component: "Cartridge parallel EEPROM"
question: "How long does a KM28C16 on a Mega Drive cartridge really take to write, and how is the chip wired on the boards nobody has traced?"
impact: low
impact_note: "saves of three Accolade titles"
filed_from: "[parallel EEPROM](../../crates/top-cart/src/eeprom/parallel.rs) (issue #213)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3630 — Mega Drive parallel EEPROM write cycle and board wiring

## Question

1. How long is a real page write, below the documented 2 ms maximum? How long
   does the chip wait for another byte, near the documented 100 µs?
2. Does the chip ignore a write that arrives while it programs?
3. What does the console read on D6-D0 while a write is pending?
4. Which part is on the *Jack Nicklaus' Power Challenge Golf* board and on the
   later *Winter Challenge* revision? Which gates select it on the *Summer
   Challenge* board?
5. What does a new cartridge hold in the EEPROM?

## Why it matters

Only the saves of *Summer Challenge*, *Winter Challenge* and *Jack Nicklaus'
Power Challenge Golf* use this part. A game that polls the chip works with any
write time. A game that waits a fixed time could fail if the model is slower
than the part.

## What the references say

- The Samsung data books of 1988 and 1993 give a 32-byte page, a maximum write
  cycle of 2 ms (commercial) or 5 ms (industrial), a byte load gap of up to
  100 µs, and an inverted D7 with the other outputs floating while a write is
  pending (`official`). They give no typical write time.
- The RetroShock PCB list records a 2K × 8 parallel EEPROM and a 7400 on the
  `ACSGEE1191 REV A` boards of two titles, without the part marking
  (`hw-measured`).
- Black Falcon Games names KM28C16-15 on *Summer Challenge* and KM28C16-20 on
  *Winter Challenge* (`hw-measured`), without the decode.

## How it could be settled

- On a cartridge, write one byte and count the time until D7 reads true. Repeat
  with two bytes a growing gap apart until the second one is lost, and record
  D6-D0 on each poll.
- Trace the gate inputs on each board and photograph the EEPROM marking.
- Read the EEPROM of an unused cartridge before its first start.

## Current implementation choice

The documented maxima: 100 µs for the load window and 2 ms from the last byte.
A write during programming has no effect, D6-D0 stay undriven, and a new save
holds `$FF`. All four images use the wiring of the inspected boards. The values
come from the data sheet, so no hack is registered.
