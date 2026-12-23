---
system: md
component: "MD ASIC revisions"
question: "What are the observable behavioural differences (shadow/highlight, PAL behaviour, timing) between FC1004, FF1004, the Toshiba T9N13BF/TC6158AF part..."
impact: high
impact_note: homebrew must run on every board revision
---
# U-0004 — Behavioural differences between integrated MD ASICs

- System: `md`
- Component: MD ASIC revisions
- Impact: **high** — homebrew must run on every board revision
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What are the observable behavioural differences (shadow/highlight, PAL behaviour, timing) between FC1004, FF1004, the Toshiba T9N13BF/TC6158AF parts, and FJ3002/FQ8007?

## Why it matters

VISION requires all board revisions that change behaviour. The TC6158AF is reported to have broken shadow/highlight; VA7 PAL behaviour is disputed. A single-ASIC model silently misleads developers targeting the other boards.

## What the references say

- **docs/research/docs-census.md, §12** — only scattered single-source notes; status `unknown`.
- **docs/research/docs-census.md, §9.2** — SEGAChips chipset-per-revision data (`hw-measured` where photos exist, otherwise `single-source`); Sega Retro hardware-revisions page disagrees with SEGAChips in places (VA4 detail), so both must be cited and conflicts kept `unknown`. MD2 VA2/VA2.3 carry a discrete YM2612 with Toshiba ASIC; TC6158AF broken shadow/highlight is `single-source`.
- **docs/research/test-rom-census.md, §6 gap 8** — no single published ROM fingerprints board revisions (`unknown`).

## How it could be settled

Self-measuring revision-fingerprint ROM (E1.7, test-rom-census gap 8): probe shadow/highlight, PAL timing, TAS behaviour, VSRAM size and VRAM mapping; store a per-board fingerprint in save RAM. Run across MD1 VA0-VA7, MD2 VA0-VA4 and Genesis 3 boards. Document route: SEGAChips MDRevisions/Models.md plus service-manual schematics (docs-census §4/§11) to select which boards to measure first.

## Current implementation choice

every Mega Drive profile uses one VDP model in `crates/top-vdp`, an early-board baseline with the late-board rule for the H40 partial column. The board options in `crates/top-md/src/board.rs` select region, version, TMSS, TAS and refresh, not an ASIC, so no per-ASIC shadow/highlight or PAL difference is modelled. No hack is registered.
