<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1450 — SECAM colour clock in the Md time domain

- System — `a2600`
- Impact — high
- Source keys and contract — Atari 2600 I/O specification (`crates/top-core/src/a2600/io.rs`), M-A26 epic #317

## Question

How is the SECAM TIA clock (3,562,500 Hz, CPU 1,187,500 Hz) represented in the project's Md tick domain, given it is not an integer submultiple of either MD master clock (53,693,175 / 3,562,500 = 15.0717; 53,203,424 / 3,562,500 = 14.9343), i.e. 45.215 ticks/colour-clock on the NTSC master or 44.803 on the PAL master instead of 45? (The PAL video oscillator at 4,453,125 Hz is a presentation-domain rate and is not scheduled; see io.rs §13.1.)

## Why it matters

SECAM consoles/games run on this clock. Rounding to 45 ticks/cc silently respeeds SECAM by ≈0.48 % fast on the NTSC master or ≈0.44 % slow on the PAL master (separate errors — not a single figure), rescaling every timed effect; a fractional accumulator touches the scheduler's determinism model for the whole family.

## What the references say

Reference CPU rates agree: NTSC 1,193,182 / PAL 1,182,298 / SECAM 1,187,500 Hz (consensus: Stella ConsoleTiming, Gopher2600 clocks.go, Woodgrain Wizard survey). NTSC 3,579,545 Hz = MD-NTSC master/15 exactly and PAL 3,546,894 Hz = MD-PAL master/15 within <1 Hz, so both fit 45 ticks/cc (plan D2). SECAM 3,562,500 Hz does neither. No reference faces this problem because none shares an Md domain.

## How it could be settled

Decide in the family ADR/scheduler cut: exact rational accumulation (e.g. a SECAM-specific tick ratio with a bounded accumulator), a separate SECAM domain, or a documented approximation with an error bound. Verify with a SECAM frame-count test (312 lines at 1,187,500 Hz must give 50.08 Hz, 23,712 CPU cycles/frame).

## Current implementation choice

Contract meanwhile: exact frequencies from the io.rs specification §13; SECAM is never run at the PAL CPU rate. The tick representation is unresolved and must not be silently rounded.
