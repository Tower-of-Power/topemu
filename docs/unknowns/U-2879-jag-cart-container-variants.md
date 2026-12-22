---
system: jag
component: executable loading
question: "Which rule is right for COFF files without three contiguous sections and for the `JagServer` type 3 run address?"
impact: low
impact_note: development uploads only
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2879 — Container variants the references read differently

- System — `jag`
- Impact — low
- Source keys and contract — [cartridge specification](../../crates/top-cart/src/microwire.rs), S-JAG-IO #571, M-JAG epic #523

## Question

Which rule is right for COFF files without three contiguous sections and for the `JagServer` type 3 run address?

## Why it matters

The wrong field starts the program at the wrong address.

## What the references say

Virtual Jaguar uses the COFF optional header and the `JagServer` run field; MAME uses the text section header and the load address. Pins and line citations are in the specification.

## How it could be settled

Compare with the Atari linker and `JagServer` documentation and with files produced by those tools.

## Current implementation choice

Follow Virtual Jaguar and reject unusual COFF layouts. Reject `JagServer` types other than 2 and 3, type 2 takes its length field, type 3 runs to the end of the file, and an entry outside the loaded text and data is refused.
