---
system: 32x
component: "SH-2 cache"
question: "What does a read from SH-2 associative-purge space ($40000000 alias) return on hardware?"
impact: medium
impact_note: "strict-mode lint must know the value class"
---
# U-0033 — Data returned by reads of associative-purge space

- System: `32x`
- Component: SH-2 cache
- Impact: **medium** — strict-mode lint must know the value class
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What does a read from SH-2 associative-purge space ($40000000 alias) return on hardware?

## Why it matters

Purge stores must never reach SDRAM (settled); purge reads are unspecified in the sections read. Ymir returns a specific constant (2312 in the low half). Copying that constant as fact would bake one emulator's choice into our spec; returning SDRAM data would be a functional bug.

## What the references say

- **docs/research/sh2-deep-dive.md, §5.4 and §9 item 8** — purge operation itself is `official` (Table 8.2, figure 8.13); read data not in the sections read; Ymir's 2312 is `single-source`; 'Reads of that space must not fall through into SDRAM; that much follows from the partition, not from the constant.'
- **docs/research/sh2-deep-dive.md, §10.2(c)** — cache test plan says: record purge-read data, do not assert 2312.

## How it could be settled

Self-measuring SH-2 ROM (E1.7): write known SDRAM patterns, read purge space in byte/word/longword widths and alignments, store returned values in save RAM (via cache-through writes). Run on real 32X hardware; Saturn hardware is a valid second data point for the chip-level behaviour.

## Current implementation choice

The current choice is implemented in `crates/top-sh7604/src/master.rs` (`Config::purge_read`). The 32X selects it in `crates/top-core/src/x32/pair.rs` (`CONFIG`).
