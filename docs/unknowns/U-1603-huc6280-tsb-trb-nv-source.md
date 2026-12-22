---
system: pce
component: "HuC6280 CPU"
question: "Do TSB and TRB copy N and V from the byte before or after modifying it?"
impact: medium
impact_note: "bit-test flags and conditional flow."
filed_from: "[HuC6280 specification](../../crates/top-huc6280/src/lib.rs) (issue #472)"
---
# U-1603 — HuC6280 tsb trb nv source

## Question

Do TSB and TRB copy N and V from the byte before or after modifying it?

## Why it matters

The instructions can set branches following a memory update differently when A changes memory bit 6 or 7.

## What the references say

Hudson HB-5 describes memory bits 7 and 6 (official). MacDonald's TurboGrafx-16 notes name the result (hardware report). Mesen2, Mednafen, ares and MAME take the original operand bits (emulator agreement against the report).

Source revisions and locations are in the [HuC6280 specification](../../crates/top-huc6280/src/lib.rs).

## How it could be settled

Use TSB on memory $00 with A=$C0, then TRB on memory $C0 with the same A. Save P and the written bytes to RAM immediately after each, for both addressing forms.

## Current implementation choice

Set N and V from the read byte and Z from A AND the read byte as in note 6.
