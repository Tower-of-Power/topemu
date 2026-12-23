---
system: tdo
component: "Disc boot records"
question: "Can every system component be loaded from its boot record as plain payload, or does the protected disc bootstrap decode or adjust some of them?"
impact: high
impact_note: "go or no-go for an open firmware"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3813 — Loading system components without the disc bootstrap

- System — `tdo`
- Impact — high
- Source and contract — [3DO drive specification](../../crates/top-core/src/tdo/drive.rs), [design note](../research/tdo-open-firmware.md), #905, M-3DO epic #422

## Question

Can every system component be loaded from its boot record as plain payload, or does the protected disc bootstrap decode or adjust some of them?

## Why it matters

The open ROM design replaces the disc bootstrap with its own loader. That fails if a component is stored in a form only the bootstrap can read.

## What the references say

Drive note 11 says that the bootstrap block is protected and that components are a payload with a 64-byte signature trailer. It does not say that all component payloads are plain, and it does not list other work done by the bootstrap.

## How it could be settled

Specify the component format from the archived vendor source. Then check on discs identified by hash that each payload starts with the expected image header.

## Current implementation choice

Stock firmware runs the bootstrap from the disc.
