---
system: n64
component: Video interface
question: "In an interlaced picture, which line of each field is the first active one for an even and an odd start value, and which field lies higher on the screen?"
impact: medium
impact_note: "a wrong answer swaps or shifts the two fields of 480-line pictures by one row"
filed_from: "[Nintendo 64 board specification](../../crates/top-n64/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5162 — Active lines of the two fields

## What is known

The vertical video register counts half-lines. The *Video Interface* page of the N64brew wiki (revision 5791) says that software changes it by two half-lines between the fields, and that the current-line register has the field in its lowest bit. The software renderer angrylion-rdp-plus halves the difference of start and end, and guesses the lower field from the order of the start values.

## Current code path

`crates/top-n64/src/scan.rs` compares line numbers without the field bit, so both fields start at the same line number. `crates/top-machine-n64/src/output.rs` calls field 0 the upper one for the host. If the lines of field 1 start half a line later, as their half-line numbers say, field 1 is the lower one.

## How to settle

A capture of the sync and video outputs of a console, or of the two fields of a test picture with numbered rows.
