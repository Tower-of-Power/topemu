---
system: md
component: "Cartridge mapper (315-5779)"
question: "What does each retail 315-5779 latch for the high bank bits, byte versus word strobes, a bank past the ROM, and a read of the /TIME registers?"
impact: high
impact_note: every banked retail cartridge
---
# U-0160 — Retail 315-5779 bank latch, strobes and /TIME reads

- System: `md`
- Component: Cartridge mapper (Sega 315-5779)
- Impact: **high** — every banked retail cartridge depends on this latch
- Source keys: Sega Genesis Technical Bulletin #20 (`official`); Genesis-Plus-GX@2499cd3 `md_cart.c` mapper write; PicoDrive@91a378c `carthw.c` SSF2 write; jgenesis@c00da91 `SsfMapper` (`single-source` each).

## Question

What does each retail Sega 315-5779 revision latch for D6–D7, byte versus word strobes, a bank number past the fitted ROM, and front-panel reset? What, if anything, drives a read of `$A130F1–$A130FF`?

## Why it matters

Bulletin #20 defines the programming model: six bank bits, fixed area 0, D0 ROM/RAM after `$200000`, D1 write protect, and a reset state that is a 32 Mbit ROM with protect clear. Emulators disagree on the extra two bits, on writes past the image, and on whether an even byte or a word is the real strobe. An implementer who follows one emulator will mis-map large carts and save overlays.

## What the references say

- **Bulletin #20** — 64 banks of 512 KiB, registers at the odd places of `$A130F1–$A130FF`, selector BN5–BN0, area 0 fixed, reset returns a 32 Mbit ROM space with write protect off (`official`). The printed page does not list the identity values 0..7 as a table. Those values are the reading of "becomes 32 Mbit ROM space" plus emulator agreement (`consensus`).
- **Genesis Plus GX, PicoDrive, jgenesis** — disagree on eight-bit versus six-bit stores, on rejecting a bank past the image, and on image-size masking (`single-source` each). Register readback has no retail measurement (`unknown`).

## How it could be settled

Fit a controllable ROM, or capture cart address lines, during odd-byte, even-byte and word writes of selectors 0–255, including values with D6 or D7 set, then reset from the front panel and from the 68000 RESET instruction. Read `$A130F1` and record which lanes are driven.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
