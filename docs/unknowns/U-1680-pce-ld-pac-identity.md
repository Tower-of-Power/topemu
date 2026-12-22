---
system: pce
component: "NEC PAC identity"
question: "Are the three NEC PAC ROM rows right and complete, and which LD-ROM² titles need a System Card 1.0 or Games Express card?"
impact: medium
impact_note: a wrong row or a missing card stops boot
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1680 — NEC PAC and required-card identity

- System — `pce`
- Impact — medium
- Source keys and contract — [pac-ld](../../crates/top-core/src/pce/ld.rs) quirks 25–26

## Question

Are the three NEC PAC boot ROM rows correct and complete (SHA-256, CRC32,
524,288 bytes, revisions), and which LD-ROM² titles need a System Card 1.0 or a
Games Express card in the slot?

## Why it matters

A wrong row rejects a good dump. A missing card can stop a title from booting.

## What the references say

ares names PAC-N10, PAC-N1 and PCE-LP1 by SHA-256; Geargrafx gives CRC32 and the
length (single-source each). No dump was available to hash here. The ares LD
media loader names no required card for any title.

## How it could be settled

Hash maintainer-supplied dumps of each PAC. Boot each LD-ROM² title with an empty
slot and with each card and record the outcome.

## Current implementation choice

Accept the three rows by SHA-256. Mount a card only when the user inserts one.
