---
system: arcade
component: "Atari System 2 EEPROM"
question: "How long does the 2804 EEPROM take to write a byte, and what does the program read meanwhile?"
impact: low
impact_note: "A game that polls the chip would wait longer on a board"
filed_from: "[Atari System 2 research](../research/atari-system-2/README.md#8-eeprom)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6551 — Atari System 2 EEPROM write time

## Question

How long does the 2804 EEPROM take to write a byte, and what does the program read meanwhile?

## Why it matters

A game that polls the chip would wait longer on a board.

## What the references say

The 2804 is a parallel EEPROM that programs one byte in milliseconds. MAME stores the byte at once
and turns off its model of a busy chip for this part. See the
[source keys](../research/atari-system-2/README.md#references).

## How it could be settled

Write a byte from a test program, read it in a loop and count the reads until the new value stays.

## Current implementation choice

A write is immediate and the next read returns the new value.
