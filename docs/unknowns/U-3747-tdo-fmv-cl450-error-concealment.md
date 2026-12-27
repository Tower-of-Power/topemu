---
system: tdo
component: "FMV cartridge, CL450"
question: "Which stream errors does the CL450 detect, and what does it do with missing macroblocks and vectors outside the picture?"
impact: low
impact_note: "scratched discs and data gaps"
filed_from: "[FMV cartridge specification](../specs/tdo/fmv-cartridge.md) (issue #903)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3747 — Limits of CL450 error detection

## Question

The manual says that a detected error abandons the picture. Which conditions count as an error?
Does a picture with a missing slice, a slice that ends early or a vector outside the picture count,
and what samples appear when it does not?

## Why it matters

Discs with read errors show it. The interrupts can also change what the driver does.

## What the references say

- CL450 manual §12.3 and §15.2 (`official`): an illegal construct or `sequence_error_code` abandons
  the picture. Decoding resumes at the next picture after a B picture and at the next I picture
  otherwise. Not every error is detected, and the manual gives no list.
- `crates/top-mpeg1/src/lib.rs`, quirks 9 and 10: the policy that TopEmu uses.

## How it could be settled

Play streams with chosen damage on a console and capture the pictures and interrupts.

## Current implementation choice

The standalone chip rejects a picture terminated by a sequence error code.
For I, P and B pictures it also uses the shared decoder's header and slice
errors and any missing macroblocks as evidence of damage (FMV spec §8).
This is a testable detection policy. The exact set on silicon remains open.
Out-of-bounds motion vectors still use edge samples. The display timeline
must identify the nearest reference for a damaged B picture.
