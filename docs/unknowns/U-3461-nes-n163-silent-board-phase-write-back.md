---
system: nes
component: "Mapper `19` submapper 2 (Namco 163 without expansion sound)"
question: "Does the sound unit of a Namco 163 write channel phases to its internal RAM on a board without the sound connection, and from which moment after power-on?"
impact: low
impact_note: "matters to a game that keeps a save in the internal RAM and leaves the sound unit enabled"
filed_from: "[Namco 163 specification](../../crates/top-cart/src/nes/n163.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3461 — Namco 163 phase write-back on boards without sound

- System — `nes`
- Impact — low

## Question

The Namco 163 stores the phase of each sound channel in its own 128 bytes of RAM and updates it while
the sound unit is enabled (`$E000` bit 6 clear). On a board without expansion sound the output is not
used. Does the unit run there and change the RAM all the same, and is it enabled at power-on?

## Why it matters

Several of these games have a battery and keep their save in that RAM. If the unit runs before the
game disables it, or if a game leaves it enabled, bytes 1, 3 and 5 of the active channels change.
A game or a test that reads them back through `$4800` can see the difference.

## What the references say

- The [NESdev wiki page of mapper 19](https://www.nesdev.org/wiki/INES_Mapper_019) (revision `24709`)
  says that the submapper describes the mixing resistor, that `$E000` bit 6 stops the internal
  operation, and that a chip without a battery may start with sound enabled. It does not say what a
  chip with a battery does at power-on. It also mentions a protection circuit for the internal RAM on
  one board.
- The [submapper table](https://www.nesdev.org/wiki/INES_Mapper_019/Submapper_table) (revision `3957`)
  describes submapper 2 only as "No expansion sound".

## How it could be settled

On a submapper 2 cartridge, fill the internal RAM with a known pattern through `$4800`, leave `$E000`
bit 6 clear for some frames, and read the RAM back. Then repeat across a power cycle with the battery
in place, reading before the first write to `$E000`.

## Current implementation choice

The sound unit is not clocked on submapper 2, so only CPU writes change the internal RAM and a save
cannot be altered by a phase update. Submappers 0, 3, 4 and 5 are unchanged.
