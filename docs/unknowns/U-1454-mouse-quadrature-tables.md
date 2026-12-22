---
system: a2600
component: "Atari/Amiga mouse"
question: "Do the Stella quadrature tables match real mouse hardware and homebrew decoders?"
impact: medium
impact_note: mouse homebrew misreads axes if wrong
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1454 — Atari/Amiga mouse quadrature encodings on real hardware

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 I/O specification (`crates/top-core/src/a2600/io.rs`), M-A26 epic #317

## Question

Do real Amiga mice (and ST mice) plugged into a 2600 produce the pin encodings Stella models (Atari mouse: per-axis Gray on pins 1/2 and 3/4; Amiga mouse: X on pins 4/2, Y on pins 3/1 — corroborated by the Amiga HRM pinout), and does the real Amiga right button on pin 9 (INPT1/3 node) need modelling for any homebrew title? Which encoding do homebrew games claiming mouse support actually decode?

## Why it matters

A game written for one encoding misreads the other (axes swapped/interleaved), so support for homebrew mouse titles depends on getting both tables — and the device-type choice per port — right.

## What the references say

Stella implements three distinct tables (TrakBall direction+phase, AtariMouse Gray, AmigaMouse interleaved) in TrakBall.hxx/AtariMouse.hxx/AmigaMouse.hxx — single-source (Stella) for the two mouse tables. MAME's CX22 Trak-Ball matches Stella's Trak-Ball structure (direction + phase bit, trakball.cpp) but MAME has no 2600 mouse devices in the controllers read. Gopher2600 has no mouse peripheral.

## How it could be settled

Hardware captures of a real Amiga mouse (and ST mouse) on a 2600 port during motion, decoded per pin; plus a survey of homebrew mouse drivers (source or disassembly) for the decode tables they implement.

## Current implementation choice

Adopt Stella's per-device tables and pin-6-only button model meanwhile (io.rs §8 items 37–40), tagged single-source (Stella); the Amiga pin pairing is corroborated by the Amiga HRM [12 in io.rs].
