---
system: md
component: "Power-on state"
question: "What do work RAM, VRAM, VSRAM, HSCROLL and stale sprite-attribute entries contain at power-on and after reset, per board, and how are they distribu..."
impact: high
impact_note: uninitialised reads are a top homebrew bug class
---
# U-0010 — Power-on contents of RAM, VSRAM, HSCROLL and sprite table

- System: `md`
- Component: Power-on state
- Impact: **high** — uninitialised reads are a top homebrew bug class
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What do work RAM, VRAM, VSRAM, HSCROLL and stale sprite-attribute entries contain at power-on and after reset, per board, and how are they distributed?

## Why it matters

Hardware state here is undefined, and emulators diverge: Kega Fusion exposes uninitialised VSRAM/HSCROLL and stale SAT entries past link=0 differently from cores that zero-initialise. VISION's hardware-lint goal needs the real distribution, plus a seeded power-on pattern for determinism (stack-review-fable §3). Affects Keystone Kapers-class homebrew directly.

## What the references say

- **docs/research/emulator-census.md, §3.2 item 8** — Kega Fusion 3.64 vs Genesis Plus GX / PicoDrive / BlastEm divergence (`hw-measured` / `consensus` as tagged there); hardware power-on state is undefined.
- **docs/research/known-bugs.md, rows MD-102, MD-103, MD-105, MD-104** — VSRAM/HSCROLL shift, stale digit sprites, clean-initialisation masking, opponent-order divergence (`single-source`, MD-104 `hw-measured`).
- **docs/research/reviews/stack-review-fable.md, §3** — proposes a seeded power-on pattern with the seed in the movie header, doubling as an uninitialised-read lint (`[lead]` design proposal, not hardware evidence).
- **crates/top-vdp/src/lib.rs, power-on / reset state** (added 2026-11-30) — No official source states the register values, FIFO occupancy, command latch, or VRAM/CRAM/VSRAM contents at power-on or after a 68000 reset. Reading the HV counter and the status register immediately after reset must not hang; the values are whatever the counters do from their own reset, which is not documented. Confidence: `unknown`. This is the counter/status half of this entry, not a second unknown: the same first-boot ROM can dump both.

## How it could be settled

Self-measuring ROM (E1.7): at first boot before any writes, checksum and dump power-on RAM/VSRAM/HSCROLL/SAT regions into save RAM (with a cold-boot vs warm-reset marker), and record the first HV-counter and status-register reads in the same dump. Repeat across boards and power cycles to characterise the distribution; the emulator then implements a seeded pattern fitted to it, not zeros by default.

## Current implementation choice

the VDP fills VRAM, CRAM and VSRAM with a repeatable pattern from a seed (`Ports::new` in `crates/top-vdp/src/ports.rs`), which the Mega Drive composition fixes at 0. 68000 work RAM and Z80 RAM start at zero (`crates/top-core/src/md/board.rs`). No hack is registered.
