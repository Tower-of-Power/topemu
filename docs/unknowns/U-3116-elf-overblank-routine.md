---
system: a2600
component: "ELF overblank routine"
question: "Is the exact 49-byte overblank routine required, or only its timing and visible effects, and does any program read RIOT RAM `$80` to `$AF` or `$E0` onward?"
impact: low
impact_note: "timing of the first frames and RAM contents."
filed_from: "ELF cartridge and Cortex-M core specifications ([`elf.rs`](../../crates/top-a2600/src/cart/elf.rs), [`top-cortexm`](../../crates/top-cortexm/src/lib.rs), issue #1146) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3116 — ELF overblank routine

- System — `a2600`
- Impact — low
- Source keys and contract — issue #1146 (R-A26-ELF), `crates/top-a2600/src/cart/elf.rs`, `crates/top-cortexm/src/lib.rs`, M-A26 epic #317

## Question

Is the exact 49-byte overblank routine required, or only its timing and visible effects, and does any program read RIOT RAM `$80` to `$AF` or `$E0` onward?

## Why it matters

The routine is copied into RIOT RAM and executed by the 6507 at every start, so its cycle timing defines the first frames. Programs also place four-bit samples at `$E0` on the hardware that the routine would play if its audio path were enabled; a program may find those bytes in RAM.

## What the references say

The hardware firmware and both emulators carry the same byte string (`vcsLib.c:28-61`, `ElfEnvironment.cxx:21-57`, `strongarm_tables.go:77-80`; consensus). Its audio write goes to an address with no function, which the vendor comment says disables sound until it is finished. This header describes the behaviour and does not reproduce the bytes.

## How it could be settled

Run a known program on hardware and read RIOT RAM and TIA after the first frame; confirm the sample table location is not used by released programs.

## Current implementation choice

The implementer writes its own routine from the behaviour in the ELF header (63 passes of one line each, three lines of VSYNC set when Y becomes `$1D` and cleared when it becomes `$20`, wait for `$00` at `$FFFF`, jump to `$1000`) and commits the source.
