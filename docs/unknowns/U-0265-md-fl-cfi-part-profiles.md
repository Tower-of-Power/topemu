---
system: md
component: "FL CFI part data"
question: "What IDs, query words, unlock addresses and geometry identify each flash-save revision?"
impact: medium
impact_note: flash save and part discovery
---
# U-0265 — FL declaration and CFI part profiles

- System: `md`
- Impact: **medium** — flash-backed saves and part discovery

## Question

For which revisions does the `FL` header select a particular CFI device?
What are its manufacturer and device words, query words, unlock addresses,
sector geometry and save-bank wiring?

## Why it matters

Part discovery and erase commands depend on the populated NOR. The
declared save span does not specify which cells an erase may change.

## What the references say

[Cartridge spec X1](../../crates/top-cart/src/flash.rs)
describes the NOR layouts and command family (`single-source` for board
layouts and instant completion). The header supplies a save span and the
spec assigns the missing values to per-device data.

## How it could be settled

Identify the fitted NOR and board revision, then compare the datasheet
with bus captures of autoselect, CFI query and the bank-select sequence.

## Current implementation choice

The generic NOR model takes a concrete descriptor. The `FL` declaration
on its own loads with saves disabled. The Cartridge board menu offers a flash
save for it, with the data-sheet values of the `S29GL064N` model 04, which is the
part Genesis Plus GX uses for every such header. The generic chip erase modeling choice
is recorded in [U-0163](U-0163-md-everdrive-model-firmware-map.md).
