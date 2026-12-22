---
system: ngp
component: "Flash protection"
question: "What locks ship set, and can the console verify, set or clear them?"
impact: medium
impact_note: a missing lock can allow unintended code or save erasure
---
# U-1353 — Flash protection

## Question

Which blocks ship protected, what does the $9A sequence change, what does an ID-mode protection read report, and can a fitted retail chip be unprotected in the console?

## Why it matters

Factory or runtime locks can prevent writes and change how erase-all behaves. Lock persistence also affects savestates and saves.

## What the references say

[The flash spec](../../crates/top-cart/src/ngp/mod.rs) cites ares’s enforced $9A lock, MAME’s protect command stub, RACE’s title workaround on block zero, and Toshiba’s hardware-qualified protection mechanism for a related commodity part. The MAME and ares $02/$80 bytes do not establish protection-bit meanings.

## How it could be settled

Probe autoselect across blocks on multiple hardware revisions. On an expendable, backed-up sample, observe protected write/erase status, run the BIOS protect call, compare lock state after reset and power cycling, and identify any external programmer mechanism from the specific part documentation.

## Current implementation choice

Use the ares per-block protect effect and skip protected targets. Carry lock state in savestates. Power-cycle persistence and unprotect require profile evidence.

Implemented in CART1 (#335): protect, program and block erase follow the spec table. Erase and protect confirmations are accepted after either setup byte (`$80` or `$9A`). A confirm `$10` is taken only at the `$5555` alias, and `$30` and `$9A` take their block from the confirm address. This is the reading of "retain the ares decoder behaviour for unresolved aliases" that the spec allows without reading the reference. Locks live in the `NFLA` instance and in savestates only, and clear when the cartridge reloads.
