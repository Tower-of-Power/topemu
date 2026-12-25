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

The *Video Interface* page of the N64brew wiki (revision 5791) records errata on the two scale registers and says a width below 8 can crash the interface. It also leaves open:

- the reset value of the sync width in the burst register, which its text and its table give differently;
- the exact effect of a leap line length below the usual one: a skipped or a stretched sync;
- which field of the five the leap pattern starts with, and the bit order. The order used here, from bit 0 up, matches the alternation the page lists for the PAL pattern in both directions.

## Current code path

`crates/top-n64/src/vi.rs` counts lines and fields for any value. It resets the burst register to zero and ignores leap lengths below the usual one. `scan.rs` scales with any value and shows none of the errata but the repeated pixels of the replicate mode.

## How to settle

Ticket R-SPEC-VI re-reads the errata; behaviour the documentation calls a crash is modelled as the reference emulator does and marked. A logic analyser on the sync output settles the leap cases.
