---
system: neogeo
component: "LSPC-A0"
question: "Does the first-generation LSPC-A0 chipset (with PRO-B0 and PRO-C0) differ from the LSPC2-A2 with NEO-B1 in any software-visible way: register read-back, the timer,..."
impact: low
impact_note: "first-generation boards (first AES revision, MV1, MV2, MV4, MV6)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2468 — LSPC-A0

- System — `neogeo`
- Impact — low
- Source keys and contract — LSPC cartridge amendment (`crates/top-lspc/src/lib.rs` §9), S-NG-AV #861, M-NG epic #816

## Question

Does the first-generation LSPC-A0 chipset (with PRO-B0 and PRO-C0) differ from the LSPC2-A2 with NEO-B1 in any software-visible way: register read-back, the timer, the sprite limit, line buffer behaviour or palette visibility?

## Why it matters

Titles and the BIOS run on first-generation boards, and a difference would show on those boards only.

## What the references say

The wiki says both chips do approximately the same thing (LSPC-A0 oldid 6155, LSPC2-A2 oldid 6156) and splits the line buffer between PRO-B0 (palette number) and PRO-C0 (colour number). MAME, Geolith and `FBNeo` model one video chip for every board. Single-source (wiki).

## How it could be settled

A hardware run of a register and line-buffer test ROM on a first-generation board and on a second-generation board.

## Current implementation choice

LSPC-A0 boards use the LSPC2-A2 contract.
