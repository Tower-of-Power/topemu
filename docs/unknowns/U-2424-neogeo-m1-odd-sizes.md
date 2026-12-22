---
system: neogeo
component: "M1 sizes beyond the plain bank space"
question: "How do M1 images that are not powers of two (one 192 KiB entry) or larger than 256 KiB (twelve 512 KiB entries) bank on the boards that carry them, and does a larger b..."
impact: low
impact_note: "MAME's mask"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2424 — M1 sizes beyond the plain bank space

- System — `neogeo`
- Impact — low
- Source keys and contract — z80_banking.rs quirk 6; S-NG-CART #840, M-NG epic

## Question

How do M1 images that are not powers of two (one 192 KiB entry) or larger than 256 KiB (twelve 512 KiB entries) bank on the boards that carry them, and does a larger bank space exist?

## Why it matters

The cartridge core and the importer must give the same bytes as a real
cartridge. A wrong choice shows only on titles or fixtures that reach this
case, and a wrong core would pass tests written from the same assumption.

## What the references say

MAME masks the bank address with the M1 size minus one and the low 18 bits, which leaves the upper part of a 512 KiB image unreachable by banks and gives a partial mask for 192 KiB. FBNeo and Geolith do not wrap.

## How it could be settled

The boards of the twelve 512 KiB entries and the 192 KiB entry, with their bank chip documented (S-NG-PROT for the CMC boards).

## Current implementation choice

MAME's mask.
