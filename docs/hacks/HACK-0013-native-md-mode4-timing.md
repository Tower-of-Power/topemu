<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0013 — Native MD Mode 4 timing

- Status: replaced-by-model. See the native 68000 session in `crates/top-vdp/src/mode4.rs`.
- Component: `top-vdp`, `HackId::NativeMode4Timing`. The ID stays allocated. Nothing requires or reports it.
- Affects: native MD programs selecting R0.M4 with R1.M5 clear. Reproduced with SHA-1 `d2af5d2324f165940fbff142e19df6a4a37aef89`.
- Former symptom with the switch disabled: rendering stopped at the first Mode 4 dot and reported the disabled hypothesis.
- Former interim model: borrow the converter's rotated slot phase, V step and VRAM order, and keep the Mode 5 port rules.
- Evidence needed: on identified PAL and NTSC boards sweep native R1 writes across active and blank lines with a tile/sprite marker, distinguishable CRAM bits and an outstanding FIFO write or DMA. Capture RGB, sync, VRAM strobes, HV and interrupt edges through both transitions.
- Limits: listed under *Known limits* in the same section.
- Unknown: [U-0002](../unknowns/U-0002-md-vdp-slot-schedule-all-modes.md).
