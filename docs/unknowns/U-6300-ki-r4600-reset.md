---
system: arcade
component: "Killer Instinct R4600 revision and boot mode"
question: "Which CPU revisions, mode streams and CP0 reset values occur on original and dedicated KI boards?"
impact: medium
filed_from: "[Killer Instinct hardware study](../research/killer-instinct/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6300 — R4600 revision and boot mode

## Question

Which CPU revisions, mode streams and CP0 reset values occur on original and
dedicated KI boards?

## Why it matters

An assumed revision can change Context aliasing, timer routing and cache diagnostics.

## What the references say

R pp. 8–9,12–13 (official) defines mode bits and revision-dependent PTEBase
behaviour. K 95,702–705 (single-source) gives the package, endianness and clock. M
mips3com.cpp:195–293,318–319,353–357 (single-source) computes a configuration and
assumes revision 2.0.

See the [source key](../research/killer-instinct/README.md#references).

## How it could be settled

On each identified PCB log mode input against the serial clock at cold reset. Use a
diagnostic to report PRId, FCR0 and Config, test independent Context bases, CP0
masks, Random and interrupt wake-up. Compare S3 and power-on.

## Current implementation choice

No driver yet. Use M's 2.0 identification as a provisional comparison profile. Keep
the revision and strap inputs explicit. Apply IDT's documented restrictions where M
differs.
