---
system: arcade
component: "Atomiswave firmware entry and failure order"
question: "When can the menu run without a cartridge, and which errors take precedence over Test and SW-2 on each BIOS?"
impact: high
filed_from: "[Sammy Atomiswave hardware research](../research/atomiswave/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5904 — Firmware entry and failure order

## Question

When can the menu run without a cartridge, and which errors take precedence
over Test and SW-2 on each BIOS?

## Why it matters

A missing-cart stop could otherwise be mistaken for a CPU fault.

## What the references say

S pp. 10–13 (official) excludes error screens and reports a ROM test. M
435–447,868–877 and F8 49–82 describe startup shortcuts.

See the [source key](../research/atomiswave/README.md#9-references).
M, C, G, F and W are `single-source` where cited.

## How it could be settled

Record the first display, bus milestones and service response on cold boots
with empty and known-good slots, both DIP states and fresh versus initialized
backup. Compare normal diagnostic failures if available.

## Current implementation choice

The driver runs `awbios` unmodified. What it does with an empty slot, as
observed on the first listing of IC23:

1. It reads the two coin inputs. With both low it skips the test of the 16 MiB
   main memory, the logo, and with it the code that turns the display on.
2. After the memory test it starts one G1 DMA of 256 bytes from program offset
   0 to `0C010000` and polls `SB_GDST`. This is the first access to the slot.
3. It shows the logo for 300 fields. A failed memory test then stops at error
   00, before the cartridge is looked at.
4. It compares the first 16 bytes of the header. An empty slot fails here,
   and the firmware stops at error 01 for a fatal cartridge fault.
5. The error text stays for 180 fields. Then a crosshatch for monitor
   adjustment appears. By the code it alternates with a second picture every
   600 fields, without end; the run stopped before the first change.

This path reads neither Test nor SW-2, and a run with both set ends on the
same picture. The firmware has no menu text. The
service menu therefore has to come from cartridge software: M0b waits for M2.
Still open: the other firmware listings, and the order of the errors on a
board with a damaged cartridge or a new backup memory.
