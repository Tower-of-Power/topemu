---
system: sms
component: "Cartridge paging"
question: "Which Janggun writes enable reversal and which update WRAM?"
impact: medium
impact_note: nonstandard boards
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0446 — Janggun reversal and multicart bus contracts

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

Which Janggun writes enable reversal and which update WRAM? Which startup pages and reset behaviour do Janggun, 4-Pak, Hap2000, Seo Jin and 188-in-1 expose?

## Why it matters

Reversed data and an incorrect fixed menu bank both affect instruction fetches.

## What the references say

The [Janggun mapper description](https://www.smspower.org/Development/Mappers) assigns reversal to bit 6 of 16 KiB pair writes (single-source). MAME reverses on bit 7 of individual 8 KiB windows but does not enable reversal on pair writes. GPGX uses the reversal setting at $4000/$8000 for its respective half, with bit 6 of a pair write becoming the reversal control. MiSTer accepts either high bit on pair writes. ares omits reversal. `ref: mame@14a711c:src/devices/bus/sega8/rom.cpp:927-971`, `ref: Genesis-Plus-GX@2499cd3:core/cart_hw/sms_cart.c:2201-2239,2342-2360`, `ref: mister-sms@bb77fbd:rtl/mapper_ctrl.vhd:305-338`, `ref: ares@99a40a4:ares/ms/cartridge/board/janggun.cpp:15-49` (single-source each). 4-Pak recalculates slot 2 on both $3FFE and $BFFF. `ref: ares@99a40a4:ares/ms/cartridge/board/pak4.cpp:19-45` (single-source).

## How it could be settled

Use known asymmetric data on identified boards and vary individual-window and paired writes independently. Observe WRAM writes at the pair addresses and the first visible banks after power-up.

## Current implementation choice

Reserve Janggun and 4-Pak for a documented explicit board or a board-evidenced content-hash entry. Keep unverified multicarts deferred from the loader. See §2.3.
