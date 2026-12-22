---
system: snes
component: "XBAND patch decode"
question: "What address width and priority govern comparator, range and transition matches on SNES?"
impact: high
impact_note: deterministic patch execution and intact game data
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3062 — How do SNES XBAND patch comparators resolve overlapping claims?

- **System** — Super NES / Super Famicom XBAND.
- **Impact** — high — deterministic patch execution and intact game data.
- **Source keys and contract** — [S-SNES-XBAND](../../crates/top-core/src/snes/xband.rs).
  Patch-table substitution and transition compare from the patent. Use the published SNES register correspondence for probe addresses.

## Question

Do retail SNES patch slots compare single byte addresses, aligned groups or qualified fetches? Which matching slot or window wins and what happens to DMA or writes?

## Why it matters

Slot width, address translation and priority determine which device owns a cycle when a normal game access crosses an overlay.

## What the references say

The Catapult patent (official design) describes programmable replacement addresses, SRAM-backed replacement entries, range windows and a priority encoder. Fullsnes (single-source, Genesis-derived map) names eleven user slots and a separate transition compare, with unconfirmed SNES addressing units. The MD model currently implements neither the replacement table nor these comparators.

## How it could be settled

Program adjacent synthetic replacements, two identical match addresses and a range overlapping a slot and a transition address. Record selected source for each byte, including CPU read, instruction fetch, write and DMA. Repeat with the table base and range endpoints displaced.

## Current implementation choice

Stage 1 only. Preserve transparent unmatched cycles and model replacement over an immutable child ROM. The retail collision, width and range rules await evidence.
