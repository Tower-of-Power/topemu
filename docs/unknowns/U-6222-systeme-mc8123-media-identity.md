---
system: arcade
component: "MC-8123 media identity"
question: "How should System E MC-8123 key regions be declared, verified, and bound into ADR-0075 savestate identity without committing keys?"
impact: medium
impact_note: "ADR-0075 media loading and clean-room compliance"
filed_from: "[Sega System E hardware research](../research/system-e/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6222 — MC-8123 immutable ROM vs key-region representation

## Question

Under ADR-0075 §3 ("Keys and factory NVRAM are regions") and `CLEAN-ROOM.md`, how should `top-arcade/src/romset/systeme.rs` represent MC-8123 8 KiB key material: as a declared `RegionId::Key` member loaded from the user's MAME set archive, as a `NO_DUMP` / optional external key file, or as a separate deterministic user-supplied key source — and what typed error should fire when it is absent or mismatched?

## Why it matters

MC-8123 keys are 8 KiB battery-backed module contents that must never be committed to this repository. Yet savestate identity and reproducible execution require binding the exact key digest alongside the immutable socket ROM digest.

## What the references say

- **ADR-0075 §3** (`docs/adr/0075-arcade-family.md`): states keys are regions verified by length, CRC32, and SHA-1 without committing media or dumps.
- **T** (`crates/top-arcade/src/romset.rs:17–26`): `RegionId::Key` already exists in `top-arcade`.

## How it could be settled

Confirm how MAME System E sets package MC-8123 keys (file name, 8 KiB size, dump status) and align with the existing `CPS2` / `CPS3` key-region pattern in `top-arcade` and `top-runtime/src/family/arcade.rs`.

## Current implementation choice

No driver yet. Never commit keys; treat missing required key material as a typed launch refusal.
