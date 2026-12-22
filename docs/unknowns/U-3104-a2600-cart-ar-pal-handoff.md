---
system: a2600
component: cartridge
question: "Does the PAL BIOS leave the same finished-load state as the NTSC BIOS?"
impact: medium
impact_note: "Note 20 rests on a static reading of the NTSC image only."
filed_from: "Supercharger finished-load contract ([`top-a2600` cartridge specification](../../crates/top-a2600/src/cart/mod.rs), note 20, issue #1145) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3104 — Supercharger finished-load state of the PAL BIOS

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`, note 20), M-A26 epic #317, issue #1098

## Question

Does the PAL BIOS leave the same zero page, registers, TIA writes, timer and RAM residue at the handoff as the NTSC BIOS, and what differs?

## Why it matters

Note 20 rests on a static reading of the NTSC BIOS (SHA-1 `cd9d030a59f5bdcc88f1f80a6cc9fc2cd932f7db`). The PAL ROM is a separate image whose code, timing constants and screen layout may differ. U-1446 already leaves its SHA-1 open.

## What the references say

Gopher2600 verifies a PAL image by MD5 and uses the same fast-load state for both regions (`bios.go:44–47`, `fastload.go:159–264`, \[7]; medium). Stella's sound load keeps a PAL BIOS copy and applies it by console region (`CartAR.cxx:91–93,104–110`, \[5]; high). Neither compares the finished state. No PAL BIOS image was available to this research.

## How it could be settled

Read the PAL BIOS with the same method as note 20 once an image with a verified digest is available (U-1446), or run it through the differential harness. Differences go into a per-region table in the header.

## Current implementation choice

Implemented in issue #1098. The fast load runs only on an NTSC console. A PAL or SECAM console with the option on keeps the real loader, and the option is part of its identity all the same, so a state made with it on never matches one made with it off. The setting offered to the player says NTSC.
