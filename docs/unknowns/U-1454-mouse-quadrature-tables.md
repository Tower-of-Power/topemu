<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1454 — Atari/Amiga mouse quadrature encodings on real hardware

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 I/O specification (`crates/top-core/src/a2600/io.rs`), M-A26 epic #317

## Question

Do real Amiga mice (and ST mice) plugged into a 2600 produce the pin encodings Stella models (Atari mouse: per-axis Gray on pins 1/2 and 3/4; Amiga mouse: interleaved pin pairs), and which encoding do homebrew games claiming mouse support actually decode?

## Why it matters

A game written for one encoding misreads the other (axes swapped/interleaved), so support for homebrew mouse titles depends on getting both tables — and the device-type choice per port — right.

## What the references say

Stella implements three distinct tables (TrakBall direction+phase, AtariMouse Gray, AmigaMouse interleaved) in TrakBall.hxx/AtariMouse.hxx/AmigaMouse.hxx — single-source (Stella) for the two mouse tables. MAME's CX22 Trak-Ball matches Stella's Trak-Ball structure (direction + phase bit, trakball.cpp) but MAME has no 2600 mouse devices in the controllers read. Gopher2600 has no mouse peripheral.

## How it could be settled

Hardware captures of a real Amiga mouse (and ST mouse) on a 2600 port during motion, decoded per pin; plus a survey of homebrew mouse drivers (source or disassembly) for the decode tables they implement.

## Current implementation choice

Adopt Stella's per-device tables meanwhile (io.rs §8), tagged single-source (Stella).
