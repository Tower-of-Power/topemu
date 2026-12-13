<!-- SPDX-License-Identifier: MPL-2.0 -->
# HACK-0013 — Native MD Mode 4 timing

- Status: active, default on. The native session exposes a switch. Strict execution reports this ID before servicing the first Mode 4 dot.
- Affects: native MD programs selecting R0.M4 with R1.M5 clear. Reproduced with SHA-1 `d2af5d2324f165940fbff142e19df6a4a37aef89`.
- Component: `top-vdp`, `HackId::NativeMode4Timing`.
- Symptom: the native word port accepted the mode switch, then the renderer stopped with `LegacySchedule`. In the cited input the guest is displaying its checksum-failure indication.
- Model: share the MD/PBC Mode 4 tile and sprite fetches, external-slot rotation, 256×192 picture and four-level DAC. Use the native 68000 word FIFO, DMA state, IRQ wiring and status acknowledgements. Sample on the H32 grid even with retained H40. Age queued writes across fetch slots and offer external slots to the native transfer engine. Reset Mode 4 fetch latches on a mode change. Resume Mode 5 with its register file and memory intact.
- Limits: absolute slot phase, native cross-mode CRAM output, FIFO/DMA service across the switch and pixels around either transition need a console trace. Fake H40's extra columns and affected sprites are outside this model.
- Removal measurement: on identified PAL and NTSC boards sweep native R1 writes across active and blank lines with a tile/sprite marker, distinguishable CRAM bits and an outstanding FIFO write or DMA. Capture RGB, sync, VRAM strobes, HV and interrupt edges through both transitions.
- References: MD VDP Mode 4 (`crates/top-vdp/src/mode4.rs`), [PBC timing](../specs/sms/pbc.md#timing-and-clocks), [U-0002](../unknowns/U-0002-md-vdp-slot-schedule-all-modes.md), prior discussion.
