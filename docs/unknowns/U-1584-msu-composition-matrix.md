---
system: snes
component: "MSU-1 physical capability matrix"
question: "Which enhancement combinations work across specific FXPAK board and firmware revisions without select conflicts or resource-dependent behavior?"
impact: medium
impact_note: "An emulator may have both devices implemented even when physical cart firmware cannot fit the combination."
---
# U-1584 — MSU-1 physical capability matrix

## Question

Which enhancement combinations work across specific FXPAK board and firmware
revisions without select conflicts or resource-dependent behavior?

## Why it matters

An emulator may have both devices implemented even when physical cart firmware
cannot fit the combination.

## What the references say

FXPAK v1.12.0 ships several chip-specific MSU interfaces (official device
source). Project release notes describe hardware generation limits, including
reduced SA-1 audio quality on Mk.II. No complete compatibility matrix was
reproduced.

## How it could be settled

Exercise known chip-plus-MSU pairs using matching board and firmware versions.
Log response on shared bank groups and compare data/audio under concurrent
chip accesses.

## Current implementation choice

Admit verified combinations with individually implemented devices and
compatible selects.

Filed from the [content spec](../../crates/top-cart/src/snes/mod.rs) and
[cartridge bus spec](../../crates/top-core/src/snes/cart.rs) in #859.
