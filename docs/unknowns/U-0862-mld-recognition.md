---
system: mld
component: "Disc recognition"
question: "Which status, TOC, VBI and data fields decide whether each PAC BIOS boots Sega software?"
impact: high
impact_note: firmware can reject a valid game
filed_from: "[Mega LD](../../crates/top-core/src/mld/bridge.rs) (reference 791, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0862 — Mega LD Disc recognition

- System — `mld`
- Impact — high
- Source keys and contract — [pac-bridge](../../crates/top-core/src/mld/bridge.rs) and P0

## Question

Which status, TOC, VBI and data fields decide whether each PAC BIOS boots Sega
software?

## Why it matters

A valid host archive can reach the player screen without qualifying for game boot.

## What the references say

Pioneer ARP2757 pp. 95, 98, 104 (official) distinguishes spindle, format, TOC
and pack tests. R:400–495 and D:544–563 (single-source, ares) expose type and
track data. P0 §1 found no validated Sega discriminator. The hardware result is
`unknown`.

## How it could be settled

Log the first divergent status and sector requests on each P0 §6 firmware hash
with movie LD, NEC, Mega LD and Mega CD controls. Compare with authored variants
changing one field at a time. Record branch outcomes, timings and hashes only.

## Current implementation choice

Let firmware decide. Test the bridge directly even when a synthetic side fails
recognition. Keep host metadata separate. R1 is a spec only. No hack added.
