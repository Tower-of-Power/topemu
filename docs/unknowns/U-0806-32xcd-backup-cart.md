---
system: 32xcd
component: backup cartridge
question: "How does a non-bootable backup cartridge affect SH CART and Main decode across RV and ADEN?"
impact: medium
impact_note: saved data
filed_from: "[32X CD composition](../../crates/top-core/src/x32cd/mod.rs) (reference 792, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0806 — 32X CD backup cartridge

- System — `32xcd`
- Impact — medium — saved data
- Source keys and contract — [composition §8](../../crates/top-core/src/x32cd/mod.rs (note 13))

## Question

How does a non-bootable backup cartridge affect SH CART and Main decode across RV and ADEN?

## Why it matters

An incorrect empty-slot assumption can send SH firmware down the cartridge branch or hide a real save device.

## What the references say

TB #33 p. 1 (`official`) requires RV for BIOS cartridge access and
control-panel return. G `cd_hw/cd_cart.c:179–244` adds storage on CD
boot. A/ `desktop-ui/emulator/mega-cd-32x.cpp:151–155` supplies no
cartridge and A `m32x/io-internal.cpp:4–22` tests child presence (each
`single-source`). Combined ID, protection, aliases and CART are `unknown`.

## How it could be settled

Compare empty slot and known-capacity test cartridges with disposable
save data. Read SH CART by byte and word, log reset selects, ID, protection
and data lanes, then exercise the BIOS routine and control panel in both
RV states. Check internal BRAM separately.

## Current implementation choice

Keep optional storage distinct from the regional store. Do not populate the empty-slot profile with G’s default cartridge. This is an M6 specification decision. No new hack.
