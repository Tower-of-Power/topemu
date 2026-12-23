---
system: md
component: "Region timing"
question: "Do VDP, interrupt and bus timings behave as the same slot sequences at 50 Hz (PAL) and 60 Hz (NTSC), or are there rate-dependent divergences?"
impact: medium
impact_note: "PAL-only timing sensitivity is proven"
---
# U-0015 — Whether MD timing behaviour scales identically at PAL and NTSC rates

- System: `md`
- Component: Region timing
- Impact: **medium** — PAL-only timing sensitivity is proven
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Do VDP, interrupt and bus timings behave as the same slot sequences at 50 Hz (PAL) and 60 Hz (NTSC), or are there rate-dependent divergences?

## Why it matters

Overdrive is PAL-only by design and proves rate-sensitive timing exists. No systematic suite runs the same checks at both rates, so a core validated only at NTSC can be silently wrong for PAL homebrew (and vice versa).

## What the references say

- **docs/research/test-rom-census.md, §6 gap 11 and §3** — Overdrive/Overdrive 2 are PAL/50 Hz only; no dual-rate systematic suite exists (`unknown`).
- **docs/research/docs-census.md, §9.2** — VA7 integrated VDP 'has broken PAL 50Hz support' (`single-source`, unverified), which would be a rate-dependent ASIC divergence if true.
- **crates/top-vdp/src/lib.rs** (added 2026-11-29) — Two measurements that are not this scaling question: the NTSC V30 picture versus the free-running counter is [U-0100](U-0100-md-vdp-ntsc-v30-picture.md), and PAL interlace field length is [U-0115](U-0115-md-vdp-pal-interlace-field-length.md). Fast H32 line length is [U-0118](U-0118-md-vdp-fast-h32-line-length.md).

## How it could be settled

Make every E1.7 self-measuring ROM region-dual from day one (test-rom-census gap 11): identical probes at 50 Hz and 60 Hz, results stored in save RAM with a region marker. Divergences found become per-rate spec rows instead of a second suite.

## Current implementation choice

PAL and NTSC share one per-line slot schedule in `crates/top-vdp`. The region changes the vertical counter, field length, V30 handling and the vertical blanking range of the picture. No rate-dependent divergence is modelled. No hack is registered.
