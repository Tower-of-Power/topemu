<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3101 — RIOT timer and TIA phase at the loader handoff

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`, note 20), M-A26 epic #317, issue #1098

## Question

At the instant the 6507 is about to fetch the opcode at $00FA after a real load, what are the RIOT timer (mode, `INTIM`, cycles left in the current interval, expiry flag) and the TIA line, colour-clock phase and strobe-set object positions? Are they the same for every load?

## Why it matters

A game cannot tell a fast load from a real one only if it cannot read these. A title that reads `INTIM` before its first sync, or that draws objects it never repositioned, would see a different value.

## What the references say

Gopher2600's fast load sets the timer to the 64-cycle divider with `INTIM` $0A and 31 cycles left, with the edge flag clear, "as in references to real tape loading" (`fastload.go:239–244`, \[7]; medium, single-source). A static reading of the NTSC BIOS puts the last timer write one frame before the handoff, a 64-cycle-divider write of $17 followed by roughly 800 cycles of instructions to the handoff. That is about twelve intervals of the 23, so `INTIM` of about $0A–$0B, in line with Gopher2600 (medium, \[19]). The same reading gives the end of the picture frame: VSYNC off, VBLANK off, all TIA registers $04–$2C written zero a few hundred cycles before the handoff, with the position strobes inside that window (medium, \[19]). No reference states the colour-clock phase, the line count or the object positions. Stella randomises the accumulator and its stub sets no TIA or RIOT state (\[5]; high); Gopher2600 sets only vertical delay, size and ball motion (\[7]).

## How it could be settled

Run the real loader on a synthesised load (media-gated) and capture timer and TIA state at the first fetch of $00FA, for NTSC and for several load sizes. If every run gives the same timer and phase, record the values as constants. If they vary with the tape's trailing silence, record the rule. A hardware capture of the same instant would settle the physical timer, but nothing here needs it.

## Current implementation choice

None yet. Note 20 requires the implementer to take the values from that run. An implementation may instead resume the real BIOS at its post-load completion frames and let it hand off itself; that satisfies this unknown by construction but needs BIOS-internal state this header does not specify.
