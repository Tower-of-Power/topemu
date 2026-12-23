---
system: md
component: "Board revision behaviours"
question: "How do TAS behaviour on later revisions, VSRAM size, Z80 open-bus reads, and VRAM mapping differ across MD board revisions?"
impact: medium
impact_note: "one ROM should fingerprint the revision"
---
# U-0012 — Revision fingerprint behaviours: TAS, VSRAM size, Z80 open bus, VRAM mapping

- System: `md`
- Component: Board revision behaviours
- Impact: **medium** — one ROM should fingerprint the revision
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

How do TAS behaviour on later revisions, VSRAM size, Z80 open-bus reads, and VRAM mapping differ across MD board revisions?

## Why it matters

These four behaviours are documented in forum lists but no single published ROM checks them all. They decide edge cases in lock primitives (TAS), scroll setup (VSRAM), and sound-driver robustness (open bus) for homebrew targeting real boards.

## What the references say

- **docs/research/test-rom-census.md, §6 gap 8** — documented in forum lists (SpritesMind revision thread) but no published all-in-one ROM (`unknown`).
- **docs/research/docs-census.md, §9.2** — per-revision chipsets from SEGAChips (`hw-measured`/`single-source` mix); Sega Retro revision page flagged 'needs cleanup' and disagrees in places, conflicts stay `unknown`.
- **crates/top-z80/src/lib.rs §22 N-02** (added 2026-11-29) — The mechanism of the Z80 open-bus byte (flat `$FF`, a last-driven latch, or per-revision), including work-RAM reads and undecoded reads, is [U-0095](U-0095-md-z80-open-bus-exact-byte.md). This entry keeps the fingerprint question: do those bytes, TAS, VSRAM population, and the VRAM map differ across boards? Which Z80 die is fitted is [U-0094](U-0094-md-z80-silicon-variant-per-board.md).
- **crates/top-vdp/src/lib.rs, column −1** — Early-board partial-column VSRAM (AND, zero, or unstable AND) and the unconfirmed H32 case are [U-0113](U-0113-md-vdp-column-minus-one-vsram.md). VSRAM population, not that partial-column value, stays here.

## How it could be settled

Self-measuring fingerprint ROM (E1.7, shared with the ASIC-differences unknown): TAS read-modify-write probes, VSRAM boundary probes, Z80 open-bus reads, VRAM mapping probes; fingerprint stored in save RAM per board. This ROM doubles as Tower of Power's revision-emulation regression test.

## Current implementation choice

one baseline serves every revision: 40 words of VSRAM, and `$FF` on undriven Z80 reads. TAS write-back to work RAM is off unless the board option `tas_work_ram_write` selects it (`crates/top-md/src/board.rs`). No hack is registered.
