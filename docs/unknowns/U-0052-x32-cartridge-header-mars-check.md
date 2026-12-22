---
system: 32x
component: "32X boot header"
question: "What exactly does the 32X mask boot ROM require in the cartridge user header (module name at $3C0-$3CF and related fields) to accept and boot a car..."
impact: high
impact_note: it is a boot gate for homebrew
---
# U-0052 — 32X mask-ROM cartridge-header acceptance (module name at $3C0)

- System: `32x`
- Component: 32X boot header
- Impact: **high** — it is a boot gate for homebrew
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What exactly does the 32X mask boot ROM require in the cartridge user header (module name at $3C0-$3CF and related fields) to accept and boot a cartridge?

## Why it matters

One MAME 0.287 setup booted only with 'MARS CHECK MODE' at $3C0 while ares, MAME 0.285, PicoDrive and Kega Fusion booted other names — either a version-specific emulator bug or a real mask-ROM condition nobody has pinned. Homebrew headers are written against folklore until this is settled.

## What the references say

- **docs/research/emulator-census.md, §3.2 item 4** — MAME 0.287 stall vs other cores booting non-'MARS CHECK MODE' ROMs; 'Exact real-hardware mask-ROM condition needs controlled verification against the disassembled mask ROM and real hardware' (`single-source`/`unknown`).
- **docs/research/known-bugs.md, row 32X-036** — Resident Evil 32X header probe: one MAME setup boots only after renaming; Alex Kidd demo boots with the earlier name elsewhere; 'Hardware acceptance is unresolved' (`single-source`). archived project notes `sega-32x.md:325-356`.

## How it could be settled

Two routes, both required: (1) controlled header-variant ROMs (E1.7) booted on real 32X hardware with each candidate module name/field, boot outcome stored in save RAM; (2) mask-ROM disassembly from a stated dump under separate review (same boundary as the BSC unknown) to name the actual check. Emulator matrix alone cannot settle it.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
