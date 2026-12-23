---
system: jag
component: "Cartridge header"
question: "Which header fields other than `$400` and `$404` does firmware or software read, and what are the position and size of the encrypted startup block?"
impact: medium
impact_note: "an open boot ROM may be ignoring a flag or checksum that matters"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3806 — Cartridge header after the entry address

- System — `jaguar`
- Impact — medium
- Source and contract — [Jaguar cartridge specification](../../crates/top-cart/src/microwire.rs), [design note](../research/jag-open-firmware.md), #791, M-JAG epic #523

## Question

Which header fields other than `$400` and `$404` does firmware or software read, and what are the position and size of the encrypted startup block?

## Why it matters

A field that selects a boot mode or a checksum would change which cartridges start. Test cartridges also need a layout that stays clear of the startup block.

## What the references say

The cartridge specification defines `$400` and `$404` only. The system specification, note 6, says an encrypted startup block belongs to the cartridge and is checked on the GPU. It gives no position, size or checksum.

## How it could be settled

Find the cartridge layout in Atari's developer documentation. The contents of the block are not needed and are not in scope.

## Current implementation choice

None in the emulator, which passes the bytes to the guest. The open ROM design ignores everything except `$400` and `$404`.
