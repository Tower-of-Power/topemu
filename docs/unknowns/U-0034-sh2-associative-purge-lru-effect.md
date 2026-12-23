---
system: 32x
component: "SH-2 cache"
question: "Does an associative purge of a cache line also clear or update that line's pseudo-LRU bits?"
impact: low
impact_note: affects only eviction order after purge
---
# U-0034 — Whether associative purge clears the line's LRU bits

- System: `32x`
- Component: SH-2 cache
- Impact: **low** — affects only eviction order after purge
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Does an associative purge of a cache line also clear or update that line's pseudo-LRU bits?

## Why it matters

Eviction order after purges changes which lines survive in cache-heavy renderers, hence timing (not data). A full CP purge zeroes LRU (official); the per-line purge case is unstated, and jgenesis carries an open note on it.

## What the references say

- **docs/research/sh2-deep-dive.md, §5.4 and §9 item 9** — 'Whether an associative purge clears that line's LRU bits is not stated... (`unknown`).' Full-purge LRU zeroing is `official` (figure 8.8 context, lines 9907-9909).

## How it could be settled

Self-measuring SH-2 ROM (E1.7): fill all ways, purge one line, then force evictions and infer the replacement order from hit/miss timing (FRT-timed); store the inferred order in save RAM. Bundle with the purge-read probe; low priority within that ROM.

## Current implementation choice

The current choice is implemented in `crates/top-sh7604/src/master.rs` (`Config::purge_resets_lru`). The 32X selects it in `crates/top-core/src/x32/pair.rs` (`CONFIG`).
