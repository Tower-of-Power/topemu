---
system: pce
component: "HuC6280 CPU"
question: "How does silicon combine multiple selected MPRs during TMA?"
impact: medium
impact_note: "MMU diagnostics and noncanonical TMA masks."
filed_from: "[HuC6280 specification](../../crates/top-huc6280/src/lib.rs) (issue #472)"
---
# U-1601 — HuC6280 tma multiple select

## Question

How does silicon combine multiple selected MPRs during TMA?

## Why it matters

A multiple-bit operand is visible to software through A and again through TMA with mask zero.

## What the references say

Hudson HB-8 documents the single-bit selection (official). MacDonald reports combination without its truth table and reports held data for mask zero (hardware observations). Mesen2 and Geargrafx OR selected bytes. ares uses AND and labels it uncertain. Mednafen pce and MAME leave the highest selected MPR in A (reference divergence).

Source revisions and locations are in the [HuC6280 specification](../../crates/top-huc6280/src/lib.rs).

## How it could be settled

Write disjoint patterns $55 and $AA into two MPRs, read both together, then use zero masks after both TMA and TAM. Repeat with differing bits in each selected MPR and on both chip revisions.

## Current implementation choice

Use OR and the persistent mapper latch as in note 2.
