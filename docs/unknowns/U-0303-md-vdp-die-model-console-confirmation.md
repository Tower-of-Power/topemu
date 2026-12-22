---
system: md
component: "MD VDP (die-model results)"
question: "Do consoles reproduce the 2026-11-30 Nuked-MD simulation results the spec now relies on?"
impact: medium
impact_note: "claims 34–46 of crates/top-vdp/src/lib.rs rest on the die model"
filed_from: "VDP implementation questions (VDP-Q, prior discussion and reference 164) on 2026-11-30"
---
# U-0303 — Console confirmation of the VDP-Q die-model results

- System: `md`
- Component: MD VDP (slots, window, sprites, V30 outputs)
- Impact: **medium** — claims 34–46 of `crates/top-vdp/src/lib.rs` now rest on a die-derived simulation rather than a console
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Do real consoles (YM7101 on an MD1, and a later integrated ASIC) reproduce the results the 2026-11-30 simulation of Nuked-MD gave? The results: the schedule switch at slot 179 / 147 with four sprite fetches on the first blank row; six / five refreshes on inactive lines; the H32 external-slot X column; column-major sprite tiles and whole-sprite flips; the window test, layout, latch and left-edge sliver; the interlace mode 2 Y bias of 256; no VSYNC and no vertical blanking in NTSC V30; the H32 sprite mask; and the copy code gating.

## Why it matters

`docs/process/CLEAN-ROOM.md` counts die analysis as `hw-measured`. Nuked-MD is derived from one die family and runs in an FC1004 configuration, and our simulation is only as good as that netlist. Kabuto's measurements agree with the model wherever they overlap: the H40 CRAM-dot column, the four first-blank-line fetches, the H40 active slot string and the mask rule. The H32 burst is the one place they disagree (U-0301). Where the die model meets Exodus's logic-analyser table, it reproduces the H40 horizontal sections, HSYNC, the H blank flag and the counter jumps exactly, and puts the H32 picture two pixels later than Exodus (U-0304, VDP-H40 re-check of 2026-11-30).

## What the references say

- **Nuked-MD sim** — see `crates/top-vdp/src/lib.rs`, citation `Nuked-MD sim`, and claims 34–46.
- **Kabuto** — agrees on the overlapping H40 points listed above. It is silent on the window, interlace mode 2 and NTSC V30 outputs.
- **BlastEm, ares, Genesis Plus GX** — agree with the die model on the window, sprite order and flip, the interlace mode 2 bias, the sixth inactive refresh, and (BlastEm) the H32 burst slot.

## How it could be settled

One self-measuring ROM pass per item on an MD1 and on an MD2 VA4 or later board. Use FIFO-sweep timestamps for the slot rows. Use captures (or the debug register on MD1) for the picture rows. For the NTSC V30 outputs, scope the composite sync on an NTSC board.

Slot rows, for each of H40 and H32 on a named board (NTSC V28 first, then PAL V28 and PAL V30, which were not simulated):

1. Keep the display on. Start a long 68000-to-CRAM DMA at a swept HV position on the last active line, and read the HV counter when the bus returns. Repeat the start sweep across the V increment. Take the external-slot count per row from the slope of length against end position.
2. Compare with the die model. External slots on the row that starts on the last active line: 48 (H40) or 38 (H32). On the `0x1FE` row: 174 or 144. A row without the switch gives 18 or 16 when active and 204 or 166 when inactive. DMA source reads after a refresh are a separate question ([U-0114](U-0114-md-vdp-inactive-line-sixth-refresh.md)), so sweep the 64 KiB VRAM destination too, which is limited by external slots.
3. In the same run, stream CRAM writes on an active H32 line and capture RGB against HSYNC. The dots should be at X = −3, 13, 45, 61, 77, 109, 125, 141, 173, 189, 205, 235, 237 and 267 ([U-0301](U-0301-md-vdp-h32-burst-external-slot.md) covers the last one).

## Current implementation choice

The implementation follows the die model. The spec rows carry `hw-measured` (die analysis). Tests that encode them should name the die model as their oracle until a console run is archived.
