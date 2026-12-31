---
system: snes
component: "NEC DSP revision and port window from the cartridge header"
question: "Which DSP-1 revision and which LoROM port window does a cartridge have when only its header is known?"
impact: medium
impact_note: "a game can get the arithmetic of another DSP-1 revision, or ports that miss a mirror it uses"
filed_from: "[cartridge content specification](../../crates/top-cart/src/snes/mod.rs) note 11 (issue #5234)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3075 — DSP-1 revision and port window from the cartridge header

## Question

The internal header says that a cartridge has a NEC DSP. It has no field for the
part, its revision or the board. Which cartridges need the DSP-1 or DSP-1A, and
which need the DSP-1B? In which banks does a `LoROM` board answer?

## Why it matters

The DSP-1 and the DSP-1B have different programs, so a game can compute other
results with the wrong one. The player also has to supply the images of the part
that is chosen. The port window decides which mirrors reach the chip (U-3011).

## What the references say

- Mesen2 and bsnes read the title. They take the DSP-1 for Pilotwings and the
  DSP-1B for every title that they do not list (consensus).
- MAME 0.289 (`snes_slot.cpp`) takes the DSP-1 for all of them (they differ).
- The board surveys show the same game with more than one marking: Super Mario
  Kart has DSP-1, DSP-1A and DSP-1B specimens with one main ROM.
- MAME moves the ports to $60–6F above 1 MiB. Mesen2 has both windows on every
  `LoROM` board. ares gives the 1B0N board $30–3F, the 1B3B and 1B5B boards
  $20–3F and the 2B3B board $60–6F.

Two of the board rules rest on one source each:

- The step from the upper banks to $60–6F at 1 MiB of ROM is from MAME only.
  Super Bases Loaded 2 (board 2B3B-01) is the game that Mesen2 names for that
  window, but Mesen2 does not choose by size. A second reference for the size
  as the test was not found.
- That the RAM size field decides whether a DSP board has RAM is from bsnes
  only. That answer also chooses between $20–3F and $30–3F.

## How it could be settled

Set the chip marking and the board name of every NEC DSP cartridge beside its
header. Run each game's own program on both revisions and compare the results
that it reads. Probe the select line of each board over all banks.

## Current implementation choice

The title table and the board rules of note 11: DSP-1 for Pilotwings, DSP-1B for
a title that is not listed. `LoROM` above 1 MiB has $60–6F. At or below 1 MiB, a
board with RAM has $20–3F and one without has $30–3F. A stronger tier names the
exact part and board.
