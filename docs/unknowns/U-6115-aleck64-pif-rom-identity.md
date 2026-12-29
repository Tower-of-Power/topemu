---
system: arcade
component: "Aleck 64 PIF-NUS boot ROM"
question: "Is the Aleck 64 PIF-NUS internal 1984-byte boot ROM byte-identical to retail NTSC PIF-NUS, and what role do normpnt.rom and normslp.rom play?"
impact: high
impact_note: "required to verify Exact boot firmware identity and BIOS recipe"
filed_from: "[Seta Aleck 64 hardware research](../research/aleck64/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6115 — Aleck 64 PIF boot ROM identity

## Question

Is the 1984-byte internal ROM inside the Aleck 64 `PIF-NUS` chip identical to
the retail NTSC `NUS-001` PIF ROM, and are `normpnt.rom` / `normslp.rom` in
MAME's `aleck64` set real motherboard ROMs or shared N64 RDP/VI helper tables?

## Why it matters

Exact mode in TopEmu requires verified firmware identified by SHA-1. A mismatch
between the 1984-byte ROM hash and the 2048-byte ROM+RAM dump (`pifdata.bin`)
would prevent clean firmware admission and BIOS recipe authoring.

## What the references say

- **MAME `aleck64` BIOS inventory** (`single-source`) declares `pifdata.bin`
  (2048 bytes, CRC32 `5ec82be9`, SHA-1 `9174eadc0f0ea2654c95fd941406ab46b9dc9bdd`)
  along with two 128-byte files, `normpnt.rom` and `normslp.rom`.
- **[docs/research/n64/hardware.md §2.14](../research/n64/hardware.md#214-firmware)**
  notes that `9174eadc…` is the 2048-byte retail NTSC PIF ROM+RAM dump hash
  (distinct from the 1984-byte ROM-only SHA-1 `b7a0070cbe4b9bcaa08ec0b76b8c4955b2ae535a`).
- **`ares` v142–v144 release notes** (`single-source`) note that Aleck 64
  requires its own PIF ROM configuration entry.

## How it could be settled

Dump the `PIF-NUS` ROM directly from an Aleck 64 motherboard (or confirm from
pinned MAME `aleck64.cpp` and `ares` database metadata) and compare the first
1984 bytes against the retail NTSC PIF ROM hash. Confirm `normpnt.rom` and
`normslp.rom` provenance in MAME `src/mame/nintendo/n64.cpp`.

## Current implementation choice

No driver yet. Keep firmware out of the repository and require owner-supplied
PIF ROM verified by hash in Exact mode.
