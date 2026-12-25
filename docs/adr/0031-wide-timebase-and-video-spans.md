<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0031 — Wide clocks and video spans

- Status: Accepted as implemented, 2026-12-24, by [ADR-0063](0063-video-frame-contract-views-interlace-rasters.md)
- Date: 2026-12-20
- Scope: Shared clocks, frame sinks, host video spans and canonical evidence
- Basis: [ADR-0002](0002-timebase-and-scheduling.md),
  [ADR-0005](0005-presentation-enhancement-integrity.md) and the
  [3DO timing audit](../../crates/top-machine-tdo/src/board.rs) §7

## Decision

Amend ADR-0002 and ADR-0005. A clock period is a nonzero u64 and its
phase is a u64 less than the period. Field cuts, dot periods and retained
line-relative starts use u64 reference ticks. This includes the host API
re-exports. Both sides of the frame sink carry the same period so a
producer never has to narrow a clock to emit dots. Counts, indices,
pixel codes, source IDs and the existing MD select arena keep their widths.

The PAL 11/10 capacity example scales the stock PAL grid by 11. Its line
is 10,990,425,600 ticks and its half-line prefix is 5,495,212,800.
The common grid at 22 times stock PAL has 7,788,000,000 ticks
per 44.1 kHz pair, and 7,155,225,000 ticks per 48 kHz pair. These examples test
representation only. ADR-0026 still determines admitted profiles, phase
policy and state validation. At 343,450,800,000,000 ticks/s a u64 timestamp
lasts about 14.9 hours. A board adopting that rate needs an explicit
horizon or rebase policy and checked grid construction.

Keep local alignment in u64 and existing rational epochs for independent
domains. Two epoch factors below 2^31 give a denominator below 2^62.
Multiplying it by a phase or period fits below 2^126. This preserves
cross-domain precision without rational arithmetic in local chip loops.
Chip counters and fixed board periods can remain narrow.

## Canonical video evidence

Choose per field. Encode exactly ADR-0005 VID2 when every referenced
span start and period fits u32, including the maximum. Ignore unused
arena entries and presentation metadata. If either value exceeds that
limit, restart the seed-zero hash with the ASCII tag VID3. Use the VID2
grammar and byte order with these changes throughout that field.

- Encode every span start and period as big-endian u64.
- Encode select run start and length as big-endian u64, zero-extending
  current MD values. Counts and pixel codes remain big-endian u32.

A system can emit both versions. Incomplete or invalid fields have no
digest. Captures formerly lost to a narrow prefix can now be complete.
The strict VID2 writer fails on wide spans, so ADR-0017 MLD1 never embeds
VID3. Its caller discards the sink on failure.
ADR-0029 NESV v1 also keeps its u32 timing words and rejects wide spans.

## Compatibility and cost

These types are runtime configuration or output arenas. They have no
state codec. Existing scheduler frontiers, board identities, File layouts
and save versions are unchanged. Rust callers must rebuild and widen
timing initializers. On 64-bit hosts the retained span grows from 16 to
24 bytes. Allocation remains per arena. The common digest path still
batches 61 initial codes in 256 bytes with no extra traversal. VID3 fits
59 initial codes and uses the same subsequent 64-code batches.
