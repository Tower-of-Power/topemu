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
