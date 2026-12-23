---
system: a8
component: The!Cart
question: "Which flash and EEPROM parts, compatibility bank masks and window permissions apply in each The!Cart mode?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "[Atari 8-bit cartridge specification](../../crates/top-cart/src/a8/mod.rs) (issue #1835)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3359 — The!Cart peripheral profile and compatibility mapping

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

## Question

Which flash and serial EEPROM commands and timing apply to each populated
board, and how do the compatibility modes compose with the Flexi registers?

## Why it matters

Flash tools, configuration persistence and inner cartridges may depend on
bank boundaries, flash status and serial readback.

## What the references say

The cartridge spec, note 8, defines pins, latch addresses, most mode
strobes and high-bit retention (single-source, Altirra). It leaves the
fitted flash and EEPROM profiles, register masks for compatibility modes,
and several interactions with the Flexi gates open.

## How it could be settled

Compare programming traces and compatibility-mode bank signatures on
32, 64 and 128 MiB boards. Measure ID reads, sector boundaries and A8 data
out while the EEPROM is selected and deselected.

## Current implementation choice

Use a single payload-sized AMD-style array, uniform 128 KiB sectors, ID
$01/$7E and the F040B unlock aliases and erase window. Use the existing
93C46 16-bit Microwire protocol with erased initial words and immediate
writes. A8 bit 7 reads serial output. Compatibility modes operate on the
primary area. Legacy 16 KiB modes reserve the bottom primary bank bit
for the half-window, use the primary write/RAM flags for both halves, and
retain the previous bank on a disable strobe. Modes 28–2F and 30–35
double the legacy bank count per mode, starting at one 16 KiB bank and
four 8 KiB banks respectively. Mode 38–3D uses the same bank counts as
30–35 with the opposite D7 enable polarity to standalone hardware.
Unlisted mode values leave both data windows unclaimed.
