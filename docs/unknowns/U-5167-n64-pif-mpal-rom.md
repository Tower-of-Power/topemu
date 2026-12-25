---
system: n64
component: PIF firmware
question: "Do MPAL consoles carry a third PIF boot ROM, and what is its SHA-1?"
impact: low
impact_note: "MPAL support only"
filed_from: "[Nintendo 64 board specification](../../crates/top-n64/src/lib.rs) (family plan, ticket S0-FAM)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5167 — MPAL PIF boot ROM

## What is known

The documentation read mentions an NTSC and a PAL boot ROM and says the region is fixed in it. It does not mention MPAL consoles. Two catalogues of dumps, read 2026-12-24, list a third image of 1,984 bytes for Brazil with the SHA-1 `a749c815e858a2487f4105022d23e7001ee6f0ec` (`reference`).

## Current code path

`crates/top-content/src/firmware/n64.rs` has a slot for that image. An MPAL console starts from it when the player has it, and from the direct boot state otherwise.

## How to settle

Hash a dump from an MPAL console.
