---
system: sms / gg
component: "Sega mapper"
question: "What state does 315-5208 power up in?"
impact: medium
impact_note: bank and save selection
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0456 — Sega paging-chip reset, shift and RAM contention

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

What state does 315-5208 power up in? Which boards implement shifts and SRAM? How is overlapping internal and external RAM resolved electrically?

## Why it matters

Unwritten pages can determine whether boot code sees the header. Simultaneously enabled RAMs can drive different bytes.

## What the references say

The [Sega mapper documentation](https://www.smspower.org/Development/Mappers) reports control zero, pages 0/1/2 for 315-5235, uncertain 315-5208 reset, and warns of contention with upper cartridge SRAM. It describes a deferred shift on the 512 KiB board. [Paging chips](https://www.smspower.org/Development/SMSPagingChips) leaves 315-5365 SRAM open (single-source). GPGX applies the shift to slot 2 immediately on a control write. `ref: Genesis-Plus-GX@2499cd3:core/cart_hw/sms_cart.c:1394-1397,1420-1423` (single-source).

## How it could be settled

Trace cold pages, control-only shift writes and subsequent writes to each bank latch on identified PCBs. Exercise upper SRAM with both WRAM states and distinct initial data.

## Current implementation choice

§2.3 uses the deferred shift on the generic 512 KiB profile, zero shift on other generic sizes, and fixes the first KiB. When both RAMs respond, reads use WRAM and writes reach both before a selected-cart mapper strobe. The result is a project convention.
