---
system: ngp
component: "TLCS-900/H undefined results"
question: "What values survive undefined flag writes, invalid BCD and exceptional division?"
impact: low
impact_note: "affects arithmetic edge-case diagnostics"
---
# U-1304 — TLCS-900/H undefined results

## Question

What values survive undefined flag writes, invalid BCD and exceptional division?

## Why it matters

Arithmetic test programs can branch on V or inspect both halves of a failed divide.

## What the references say

Official CPU900H pp.7–8,68–69,73–76,150 specify valid decimal cases, division V and undefined outputs. ares [8] models undefined flags as zero. Mednafen [11] agrees on the divide-by-zero halves. Their overflow tests differ from the manual.

Numbers refer to the [CPU spec and pinned references](../../crates/top-tlcs900/src/lib.rs).

## How it could be settled

Sweep BCD inputs and C/H/N, seed complementary flag patterns for L arithmetic, BIT and TSET, and test signed and unsigned boundaries including minimum divided by −1. Capture both halves and SR.

## Current implementation choice

Spec only. Use documented flags first. Apply §4 ares defaults for unspecified values and use mathematical quotient bounds independently of truncated output.
