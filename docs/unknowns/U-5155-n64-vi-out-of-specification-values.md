---
system: n64
component: Video interface
question: "What does the video interface output for register values outside the documented range: a width below 8, and the scale values the documentation lists as errata?"
impact: low
impact_note: "homebrew and test ROMs; retail titles use the documented values"
filed_from: "[Nintendo 64 board specification](../../crates/top-n64/src/lib.rs) (family plan, ticket S0-FAM)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5155 — Video interface out-of-specification values

## What is known

The documentation records errata on the two scale registers and says a width below 8 can crash the interface.

## Current code path

`top-n64` holds the register file and no behaviour.

## How to settle

Ticket R-SPEC-VI re-reads the errata; behaviour the documentation calls a crash is modelled as the reference emulator does and marked.
