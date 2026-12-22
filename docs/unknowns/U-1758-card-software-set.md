---
system: pcfx
component: "PC-FXGA software coverage"
question: "Which register, packet and timing behaviors do in-scope programs use, and what role does the second N-nyuu disc have?"
impact: low
impact_note: "acceptance set only."
filed_from: "[PC-FXGA feasibility](../research/pcfx-fxga-feasibility.md) report (S-FX-GA #668) on 2026-12-21"
---
# U-1758 — PC-FXGA software coverage

## Question

Which register, packet and timing behaviors do in-scope programs use, and what role does the second N-nyuu disc have?

## Why it matters

An observed usage matrix defines phase G acceptance coverage.

## What the references say

The feasibility scan found Aurora addresses in both retail discs. PCFXemu describes Same Game FX textured and lit primitives, and Bully Off texture, sprites and timing paths. The disc recipes document multi-file startup, and the reference identifies a data-only second N-nyuu disc. Static evidence and title-specific reference paths do not establish an exhaustive hardware trace.

The [Aurora specification](../../crates/top-huc6273/src/lib.rs) identifies the sources and confidence levels.

## How it could be settled

Trace both retail discs and selected uploads with MMIO, packet layouts, modes, command timing and media requests identified by content hash.

## Current implementation choice

None yet. The specification defines the documented behavior.
