---
system: sms / gg
component: "Codemasters mapper"
question: "Do Codemasters boards decode exact bank addresses or whole slots?"
impact: medium
impact_note: bank writes
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0457 — Codemasters decode and SRAM enable

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

Do Codemasters boards decode exact bank addresses or whole slots? On the SRAM board does a slot 1 write setting bit 7 also change its ROM bank?

## Why it matters

A bank write away from the slot base, or enabling SRAM while reading slot 1, distinguishes the mappings.

## What the references say

The [Codemasters mapper description](https://www.smspower.org/Development/Mappers) and ares describe slot-wide writes. The wiki lists the mirrors for all three slots. [MacDonald §2](https://www.smspower.org/uploads/Development/smstech-20021112.txt) described the lower 32 KiB as fixed (single-source, older account). ares updates the slot 1 bank on an enable write. MAME uses exact register addresses and retains slot 1 while enabling SRAM. GPGX also uses exact register strobes. `ref: ares@99a40a4:ares/ms/cartridge/board/codemasters.cpp:32-51`, `ref: mame@14a711c:src/devices/bus/sega8/rom.cpp:799-827`, `ref: Genesis-Plus-GX@2499cd3:core/cart_hw/sms_cart.c:1873-1894` (single-source each).

## How it could be settled

Write both base and non-base addresses on an identified board. On the SRAM board change only the low bits during an enable write and read a distinct slot 1 sentinel.

## Current implementation choice

The §2.3 override chooses slot-wide decode, preserves slot 1 on SRAM enable and selects its ROM bank from the low seven bits on disable. Upper-slot SRAM writes update only SRAM.
