---
system: md
component: "Paprium cartridge"
question: "What are the retail command timings, as distinct from the public replacement?"
impact: medium
impact_note: the public model is not the retail board
---
# U-0169 — Paprium retail commands and revision map

- System: `md`
- Component: Paprium cartridge
- Impact: **medium** — one title whose public model is a replacement, not the retail board
- Source keys: mega-ppm@84be6bd `paprium.sv`, `sdram_io.sv`, `mame.h`, `paprium.c` (`single-source`); Paprium MiSTer README on lineage (`single-source`).

## Question

What are the retail command, acknowledge, protection, reset and unknown-opcode timings, and how do they differ across cartridge revisions?

## Why it matters

The public replacement exposes dual-port RAM in the first 8 KiB, an SDRAM window, a command word at `$001FEA`, and status bits at `$001FE4` and `$001FE6`. The same sources substitute startup and protection behaviour. Implementing the replacement and calling it the cartridge will boot a different program from the retail board.

## What the references say

- **mega-ppm** — the guest-visible map summarised in the cartridge spec (`single-source` for that replacement).
- **Lineage notes** — the replacement is not a trace of the retail coprocessor (`single-source`).
- **Retail command timing** — `unknown`.

## How it could be settled

Compare command and DMA traces on retail revisions with the public replacement profile. Keep the two as separate board profiles.

## Current implementation choice

`Mapper::PapriumReplacement` implements the W1 map and hands commands to a
deterministic peer. The peer supplies SDRAM contents, source pointer and
completion edges. The mapper provides the handshake response and applies
the overlay commands on completion. Other command semantics, including
DMA setup and save protocols, need registers and payload formats before
they can be implemented.

The model resets the pointer and overlay and reseeds shared RAM, preserving
the SDRAM contents. It accepts only completed CPU word writes as submissions,
keeps one pending submission until service starts, and gives an in-flight
command priority over further submissions. SDRAM reads outside populated
storage are undriven. Confirm reset effects, pointer wrap, CPU writes to the
SDRAM aperture and command overlap behavior against the public replacement.
