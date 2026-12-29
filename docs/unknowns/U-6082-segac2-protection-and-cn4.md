---
system: arcade
component: "System C/C2 protection, counter/timer, and CN4 link"
question: "What are the exact state machines of the 317-xxxx protection chips, the $880100 counter/timer, and the Puyo Puyo 2 CN4 link board?"
impact: medium
impact_note: "Poto Poto, Puyo Puyo 2, and optional 4-player versus link"
filed_from: "[Sega Mega Drive-based arcade boards hardware research](../research/md-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6082 — System C/C2 protection internals, $880100 counter/timer, and CN4 link

## Question

What is the full hardware state machine behind the `317-xxxx` / EPM5032 protection devices (especially where *Poto Poto* `317-0218` and *Puyo Puyo 2* `317-0228` deviate from a simple 256×4-bit FIFO lookup), what hardware responds to `$880100` counter/timer writes, and what is the protocol of the unreleased *Puyo Puyo 2* CN4 `PUYO2Z80` link daughterboard?

## Why it matters

Almost all commercial System C/C2 titles query `$800000` during boot and gameplay, and *Poto Poto* and *Puyo Puyo 2* are explicitly noted as requiring workarounds beyond the basic 256×4-bit table model. The `$880100` port is written by nearly all titles except *Puyo Puyo 2* and *Poto Poto*, and *Puyo Puyo 2* periodically polls `$880101–$880131` for a CN4 link board.

## What the references say

MAME `segac2.cpp` (`7713cf7196a5f412c206117ce2c0d01320e5379f`, lines 49–55, 100–145, 646–740, `single-source`) documents the 2-stage 4-bit FIFO model for `$800000`, notes workarounds for *Poto Poto* and *Puyo Puyo 2*, stubs `$880100` counter/timer commands `$00..$1E`, and records Mike Moffitt's partial disassembly of the *Puyo Puyo 2* CN4 `PUYO2Z80`/`PUYO268K` handshake without TX/RX protocol documentation or Z80 firmware dumps.

## How it could be settled

Perform black-box stimulus/response sweeps on original `317-xxxx` EPLDs (recording behavioral specs without importing third-party lookup tables), trace `$880100` chip selects on a System C2 PCB, and inspect an authentic CN4 link daughterboard if one surfaces.

## Current implementation choice

No driver yet. Implement only the observable `$800000` FIFO + palette-base interface and keep protected sets inventory-only until authorized/measured behavioral recipes are verified; treat `$880100` as a logged stub.
