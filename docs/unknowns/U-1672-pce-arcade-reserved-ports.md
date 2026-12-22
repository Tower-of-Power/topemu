---
system: pce
component: "Arcade Card"
question: "Do Pro and Duo differ in control D2, unused port reads, version-low bytes, shift/rotate readback and manual offset addition?"
impact: medium
impact_note: "register probes and address sequences."
filed_from: "[PC Engine CD-ROM² interface specification](../../crates/top-core/src/pce/cd.rs) (#493)"
---
# U-1672: Arcade Card reserved bits and ALU readback

## Question

Do Pro and Duo differ in control D2, unused port reads, version-low bytes, shift/rotate readback and manual offset addition?

## Why it matters

Software can probe version bytes or rely on increment wrapping and trigger mode 11 on either card.

## What the references say

Mesen2 and Mednafen agree on common offset and increment arithmetic. Ares Duo has a distinct mode-11 arithmetic expression. Mesen2 reads back all shift/rotate bits; Mednafen and ares mask the commands to four bits and expose extra version/ID fields. The revisions and source locations are listed in the [CD interface specification](../../crates/top-core/src/pce/cd.rs).

## How it could be settled

Run one register-matrix witness on each card. Include positive offsets with D3 set, D2 set/clear, all four trigger modes and writes with only high ALU bits set.

## Current implementation choice

Use the common offset arithmetic on both cards, including manual add, and the primary ALU readback with a defined zero shift. `$1AFE/$1AFF` read `10 51`; `$1AFC/$1AFD` are left undecoded as in Mesen2.
