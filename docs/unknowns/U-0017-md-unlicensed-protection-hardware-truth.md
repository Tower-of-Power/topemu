---
system: md
component: "Cartridge protection devices"
question: "What do the unlicensed-cartridge protection devices and bit-swap mappers actually do on PCB hardware, per family?"
impact: medium
impact_note: "emulator responses are modelled stand-ins"
---
# U-0017 — Real logic of unlicensed cartridge protection and mapper devices

- System: `md`
- Component: Cartridge protection devices
- Impact: **medium** — emulator responses are modelled stand-ins
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What do the unlicensed-cartridge protection devices and bit-swap mappers actually do on PCB hardware, per family?

## Why it matters

Emulators ship fixed responses and small state blocks as stand-ins for dozens of protection families (PicoDrive carthw.cfg, Genesis Plus GX md_cart.c). Those responses are identified as modelled, not validated; homebrew and preservation work hitting these boards inherits the guess.

## What the references say

- **docs/research/known-bugs.md, Per-title workaround inventory (cartridge mapping/protection)** — PicoDrive protection entries for cart I/O and upper-window families; Genesis Plus GX checksum-based protection database with explicitly tentative/inferred behaviours (Super Donkey Kong 99, Tekken 3 Special, Rockman X3 and others); 'The original logic needs PCB or console validation per family' (`single-source`).
- **docs/research/known-bugs.md, row MD-134** — Super Bubble Bobble (Taiwan): ares patches the program, PicoDrive/GPGX supply protection responses; which matches hardware is unstated (`single-source`).

## How it could be settled

Per-family hardware work, not one ROM: dump/validate each protection family's read/write responses on console with the original PCB (or a faithful reproduction), starting with the families the inventory marks tentative. Interim: keep emulator responses tagged `single-source` in specs and never promote them to `consensus`.

## Current implementation choice

the Realtec, multicart, Radica, WD1601 and SF-001/002/004 mappers in `crates/top-cart/src/board.rs` follow the reference models cited in `crates/top-cart/src/mapper.rs`, except that the CPU reset pulse of the Realtec reference model is not reproduced. Protection-dependent low-ROM paging has no model, and no hack is registered.
