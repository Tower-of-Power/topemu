---
system: neogeo
component: "CMC C scramble coverage"
question: "Is the CMC address-scramble table of step 1 complete for every index a cartridge can reach, and how does the CMC address a C region of 1.5 times a power of two (48 MiB)?"
impact: medium
impact_note: "sprite data of every CMC cartridge; MAME's tables and 48 MiB rule"
filed_from: "[Neo Geo protection spec](../../crates/top-cart/src/neogeo/protection.rs) (issue #843) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2430 — CMC C scramble coverage

- System — `neogeo`
- Impact — medium
- Source keys and contract — protection.rs quirks 3-5; S-NG-PROT #843, M-NG epic

## Question

Is the CMC address-scramble table of step 1 (bits 8-15 chosen by bits 16-23) complete for every index a cartridge can reach, and how does the CMC address a C region of 1.5 times a power of two (48 MiB)?

## Why it matters

MAME's own notes say the step-1 table is incomplete for lack of data. A wrong entry moves 4-byte groups of sprite data on every CMC cartridge whose C reaches the affected addresses. The 48 MiB rule decides the last third of C on `mslug4` and `preisle2`.

## What the references say

MAME and `FBNeo` use the same nine tables per chip family. MAME special-cases 48 MiB and 96 MiB C sizes. `FBNeo` derives the same split rule for any size. Geolith takes decrypted `.neo` files and has no opinion.

## How it could be settled

Whole-region SHA-256 of the decrypted C of each CMC recipe against the pinned oracle (I-NG-QUAL), plus a check that no tile code used by the game falls in a group the incomplete entries would move. A hardware C dump read through a CMC board would settle it.

## Current implementation choice

MAME's tables and the 48 MiB rule (`consensus (MAME, FBNeo)` on the rule).
