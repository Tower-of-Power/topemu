---
system: pcfx
component: "PC-FXGA memory and gate-array differences"
question: "What are the retail gate-array version and Aurora configuration values, and which memory or address strap differences exist between PC-98 and DOS/V cards?"
impact: medium
impact_note: "card composition only."
filed_from: "[PC-FXGA feasibility](../research/pcfx-fxga-feasibility.md) report (S-FX-GA #668) on 2026-12-21"
---
# U-1755 — PC-FXGA memory and gate-array differences

## Question

What are the retail gate-array version and Aurora configuration values, and which memory or address strap differences exist between PC-98 and DOS/V cards?

## Why it matters

Board configuration determines bank wrapping, memory decoding and state layout.

## What the references say

The PC-98 parts list and board documents establish 2 MiB main RAM and 1 MiB KING RAM, with the card BIOS selecting 4-Mbit DRAM mode. The gate-array register address is documented, but its numerical version is not. The Aurora manual gives a 9-bit card texture format, a nominal 16-bank organization, and the encoding for 8, 16 or 32 banks. PCFXemu reports a 12-bit, 32-bank, revision-1 configuration.

The [Aurora specification](../../crates/top-huc6273/src/lib.rs) identifies the sources and confidence levels.

## How it could be settled

Read the gate-array version and Aurora config on both retail variants and verify their device population and mirrors.

## Current implementation choice

The front end takes explicit bank-count, texel-width and revision straps. The
default uses the manual’s nominal 16 banks and 9-bit texels, with revision zero
for the unspecified revision. Bank accesses wrap at the populated capacity.

Phase G uses the documented 2 MiB main RAM and 1 MiB KRAM with 4-Mbit DRAM
mode, nominal 9-bit/16-bank Aurora straps, and a zero gate-array version
until retail readbacks can be captured.
