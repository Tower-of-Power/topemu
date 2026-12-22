---
system: gb
component: "Pocket Camera"
question: "On `MAC-GBD` + `M64282FP`, how does clearing `$A000` bit 0 mid-capture pause/resume SRAM writes, what is `$A005`'s exact analog curve, and is capture 32446 or 32448 M-cycles?"
impact: low
impact_note: "Homebrew camera apps aborting captures early or sweeping `$A005` calibration."
filed_from: "[Game Boy cartridge](../../crates/top-core/src/gb/cart/mod.rs) and [cartridge resolver](../../crates/top-cart/src/gb/mod.rs) specifications (issue #762) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2058 — Pocket Camera mid-capture cancellation, `A005` calibration and progressive SRAM writes

- System — `gb`
- Impact — low
- Source keys and contract — Pocket Camera specification (`crates/top-core/src/gb/cart/camera.rs`), R-CART #762, M-GB epic #742

## Question

On physical `MAC-GBD` + `M64282FP` Game Boy Camera cartridges: (1) how does clearing bit 0 of `$A000` mid-capture pause and resume the internal pixel-readout state machine and expose partially written SRAM tiles, (2) what is the exact analog transfer curve of register `$A005` (zero-point calibration `Z` and reference voltage `O`), and (3) is the exact capture duration `32446` M-cycles (Pan Docs) or `32448` M-cycles + phase (SameBoy)?

## Why it matters

Homebrew camera apps that abort/pause captures early or sweep `A005` calibration settings can observe partial SRAM updates or brightness/offset shifts that current emulators simplify.

## What the references say

Pan Docs (`src/Gameboy_Camera.md:92-95,187-220,295-470`, single-source via Antonio Niño Díaz) states that clearing `$A000` bit 0 stops capture, lets SRAM be read with partial tiles written so far, and resumes with the original parameters when bit 0 is set again; it also computes `32446 + (N ? 0 : 512) + 16 * exposure` M-cycles. SameBoy (`Core/camera.c:155-163`) uses `129792 + (N ? 0 : 2048) + 64 * exposure + (align & 4)` T-cycles, refuses to cancel an in-progress capture, evaluates pixels lazily on `$A100–$AEFF` reads, and ignores `$A005`. mGBA (`src/gb/mbc/pocket-cam.c:45-142`) completes capture instantaneously without timing or edge enhancement.

## How it could be settled

Logic-analyzer and SRAM-dump measurements on a real `MGB-MGBD-10` Game Boy Camera cancelling `$A000` bit 0 at known M-cycle offsets and sweeping `$A005` values under constant illumination.

## Current implementation choice

Follow SameBoy's `PHI`-clocked capture countdown and ignore mid-capture cancellation, while committing the processed 3,584-byte 2bpp tile buffer to SRAM bank 0 `$A100–$AEFF` upon timer expiry using the latched 128×112 `L8` frame.
