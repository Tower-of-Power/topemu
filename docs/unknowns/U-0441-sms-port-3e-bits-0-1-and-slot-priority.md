---
system: sms / gg
component: "Memory control"
question: "What is the cold $3E latch on each ASIC?"
impact: high
impact_note: boot memory map
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0441 — Memory-control reset and slot arbitration

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

What is the cold $3E latch on each ASIC? Do bits 1–0 affect any device? Which device drives a disabled-WRAM read, and which cartridge/BIOS/card/expansion combinations contend?

## Why it matters

A write at $FFFF can change WRAM, external RAM, the page latch or some combination of these.

## What the references say

MacDonald observed cartridge priority over BIOS on his SMS1 and an AND of data on his SMS2. The WRAM-disabled result was untested. [Hardware notes §4](https://www.smspower.org/uploads/Development/smstech-20021112.txt) (hw-measured for the two tested slot pairs). MAME uses $E0 with BIOS or $A8 without, separates RAM storage from mapper writes, and forwards bank writes to enabled media. `ref: mame@14a711c:src/mame/sega/sms_m.cpp:530-631,880-888` (single-source).

## How it could be settled

Capture select strobes and data on each board before the first $3E write and for each pair of enabled devices. Exercise $FFFF with the cart and WRAM independently disabled.

## Current implementation choice

Use §1.2 for effective bits and §2.3 for every memory cycle. On SMS2 bit 6 gates cartridge latches independently of WRAM. In the upper window, when both RAMs respond, read WRAM and store in both using the pre-write selects. With neither, return $FF. Direct boot sets $AB on SMS2, $A8 on GG.

PROFILES1 selects $E0 at BIOS entry on SMS and $A0 on GG. Its BIOS page latches start at 0/1/2 and retain their state while disabled. See `system §3.3` (`crates/top-core/src/sms/bios.rs`) for the fixed first KiB and page wrapping. On a banked BIOS board, observe the address and select lines before any page write, then vary high page bits and repeat writes with BIOS and cartridge independently selected. This distinguishes physical page wiring and strobe gating from the project's modulo rule.
