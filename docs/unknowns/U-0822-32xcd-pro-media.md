---
system: 32x, 32xcd
component: "PRO music and SD"
question: "Which MD+ timings, queue rules and SD effects apply to each firmware and FPGA configuration?"
impact: medium
impact_note: music and saves
filed_from: "[32X CD RAM carts](../../crates/top-cart/src/x32cd/ram_cart.rs and ../../crates/top-core/src/x32/pro.rs) (reference 798, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0822 — PRO MD+ and SD behavior on the 32X

- System — `32x` and `32xcd`
- Impact — medium, music sequencing and file-backed saves
- Pins and contract — [RAM carts §§4–7](../../crates/top-cart/src/x32cd/ram_cart.rs and ../../crates/top-core/src/x32/pro.rs)

## Question

Which firmware and FPGA combinations enable MD+ at the disc-first alias?
What are the real queue overflow, completion, stop/resume, loop and gain
rules? Which SD operations and backup extents persist across menu launches?

## Why it matters

A replaced track request can select different music from a dropped one.
A successful directory reply can mislead software about whether a save
can be reopened. An oversized save export can include unrelated memory.

## What the references say

K9 in [cartridge spec](../../crates/top-cart/src/lib.rs) describes a replaceable
pending word (**official** for the reference design). M 116–204 drops
the third command and processes one per VBlank. R 138–146 leaves the
disc alias, gain and latency unresolved. I 78–130 acknowledges directory
creation without creating a directory. R 62–65 reports 256 KiB saved by
the OS, while E 1294–1329 exports a 512 KiB bank or the whole slot
(**single-source** each). Shipping behavior on a 32X remains **unknown**.
See also [U-0167](U-0167-md-flash-cart-command-matrix.md).

## How it could be settled

For each named firmware and FPGA configuration, pair an authored cartridge
with numbered tones of non-sector lengths. Probe both bases in the
corresponding boot modes, submit three distinct commands before completion,
timestamp busy edges and capture audio through stop, reset, resume and loop.
Use a disposable SD image to compare directory, short read, failed write
and bank 31 markers after a return to the menu and cold restart.

## Current implementation choice

C9b uses the fork's MD+ command subset, CUE numbering, and EDIO ports in
the explicit PRO board. The command queue, playback cursor, SD bytes, and
in-flight EDIO transactions are saved. The bounded card uses the capacity
rule in [RAM carts §6](../../crates/top-core/src/x32/pro/edio.rs).
Hardware confirmation is open.
