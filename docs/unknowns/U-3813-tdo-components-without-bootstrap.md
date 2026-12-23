---
system: tdo
component: "Disc boot records"
question: "Can every system component be loaded from its boot record as plain payload, or does the protected disc bootstrap decode or adjust some of them?"
impact: resolved
impact_note: "components are plain; a check on real discs remains"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3813 — Loading system components without the disc bootstrap

- System — `tdo`
- Impact — resolved
- Source and contract — [3DO drive specification](../../crates/top-machine-tdo/src/drive.rs), [boot specification](../specs/3do-open-firmware-boot.md), [design note](../research/tdo-open-firmware.md), #905, M-3DO epic #422

## Question

Can every system component be loaded from its boot record as plain payload, or does the protected disc bootstrap decode or adjust some of them?

## Why it matters

The open ROM design replaces the disc bootstrap with its own loader. That fails if a component is stored in a form only the bootstrap can read.

## What the references say

Answered by §4 of the [boot specification](../specs/3do-open-firmware-boot.md) (`official (vendor source)`). The operating system and helper components are plain payloads with a 64-byte trailer. The bootstrap does not decode them. It places and enters them, and the specification describes that work. Stock DIPIR can also use a loader built into the ROM instead of the disc's. One class differs: the earliest discs have only an old helper component, whose payload is unusable. It is tracked in [U-3887](U-3887-tdo-old-helper-code-discs.md).

## How it could be settled

Check on discs identified by hash that the two payloads start with the expected headers (survey T2).

## Current implementation choice

Stock firmware runs the bootstrap from the disc.
