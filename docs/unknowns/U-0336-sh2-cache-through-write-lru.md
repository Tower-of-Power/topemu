---
system: 32x
component: "SH-2 cache"
question: "Does a cache-through write (TAS through the alias included) whose tag matches a valid line rewrite the LRU as a write hit?"
impact: low
impact_note: eviction order only
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0336 — Whether a cache-through write that matches a tag updates LRU

- System: `32x` (also Saturn: same SH7604 cache)
- Component: SH-2 cache
- Impact: **low** — changes only which way a later miss in that set evicts
- Filed: 2026-12-04, from prior discussion

## Question

A write to the cache-through alias (address bits 31:29 = 001) of a line that
is valid in the cache compares the tag but writes nothing into the data
array. Does that tag match rewrite the set's pseudo-LRU bits as a write hit
would, or leave them unchanged? The same question applies to a `TAS.B` whose
address is in the cache-through alias, because its write is a cache-through
write.

## Why it matters

The LRU bits pick the victim of the next allocating miss in the set. Code
that polls a shared flag through the cache-through alias while it works on a
cached copy of the same line may evict a different way under each answer.
That affects later hit timing and can change how long stale data stays
visible when software mixes aliases. Hitachi recommends accessing shared
flags through the cache-through area and bulk data through the cacheable
area (H §8.5.3, pp. 227–228). A flag and cached data can share a line if
software does not align them to separate lines.

## What the references say

- Hitachi SH7604 Hardware Manual ADE-602-085C rev. 4.0, §8.4.3, p. 220
  (`official`): "Writes on the cache through area are compared to the
  address tag; except for the fact that nothing is written to the data
  array, the operation is the same as the write shown in figure 8.5."
- Same manual, §8.4.5, p. 222 (`official`): "the LRU information is
  rewritten when a cache hit occurs during a read, when a cache hit occurs
  during a write, and when replacement occurs after a cache miss."
- H §8.3 table 8.2 and the opening of §8.4.3 say that 001 accesses
  bypass the cache (`official`). H §8.4.1 calls a valid tag match a hit
  in the context of cache-enabled CPU reads (`official`). The manual
  leaves the LRU outcome of a 001 write implicit. Its comparison to an
  ordinary write is consistent with an LRU update. Its description of
  bypassing the cache is consistent with suppressing the update.
- For the cacheable partition the question is settled: a `TAS.B` write that
  matches is a write hit and updates LRU (§8.4.4 with §8.4.5; S-SH2 §
  "Unified cache and aliases"; prior discussion).
- No emulator source was consulted for this entry.

## How it could be settled

E1.7 cache ROM, each CPU separately: disable interrupts, park the peer, and
execute from the cache-through alias. Keep stack and result writes out of
the test set. For each trial, initialize memory with the cache disabled,
purge with CCR.CP and enable the cache in four-way mode with operand
replacement enabled. Use 16-byte-aligned SDRAM lines A and B separated by
0x400 bytes. Load A then B through the cacheable alias. Read the set's LRU
and verify the tags in ways 3 and 2 through the address array (H §8.4.9).
The starting LRU should be 011110.

Run separate trials for a longword store and a `TAS.B` through A's
cache-through alias, and repeat each using A's cacheable address as a
positive control. Include a no-write control to check that the readback
sequence preserves LRU. Use the same address-array readback immediately
after each operation, with no ordinary read of A or B in between.
011110 means unchanged. 011111 means the write made way 3 most recent.
Record the starting and final LRU and valid tags. Read way 3 directly
through the data array and read backing memory through 001 after capturing
the LRU to verify the write and identify any cache-data update. Save the
results outside the test set.

## Current implementation choice

Unchanged LRU. Both the fold (`top-sh7604`, no lookup outside partition 000)
and the reference model (`top-sh2-reference`) leave LRU and line data alone on
a cache-through write. `tas_through_alias_leaves_lru_u0336_interim` in
`crates/top-sh2-lockstep/tests/cache_lru.rs` pins the interim. The reason for
this choice: H §8.3 and §8.4.3 describe 001 as bypassing the cache,
so keeping the existing model is a reasonable interim reading. Not a registered hack.
