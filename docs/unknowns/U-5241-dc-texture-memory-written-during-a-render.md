---
system: dc
component: "PowerVR2 renderer"
question: "Which tiles of a running render see a write to texture memory, palette or fog table, or the render's own output?"
impact: low
impact_note: "programs that change texture memory while a render runs, and strip buffers"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5241 — PowerVR2: texture memory written during a render

- **Question** — When the CPU, a DMA transfer or the tile accelerator writes texture memory during a render, or the render itself writes a finished tile, which later tiles read the new data? The same question holds for the palette, the fog table and the registers.
- **Why it matters** — A render that takes its input once, at the start-render write, cannot show such a change. With strip buffers the output must also reach memory while the render still runs, because the display reads it.
- **What the references say** — The system architecture document has the renderer read the region array, lists, parameters and textures from texture memory and write finished tiles to the same memory. It tells programs to double-buffer the lists (§3.7) and describes rendering to a texture as two renders (§3.4.10). No statement found on a write during a render. The offline reference renderer reads live memory, so its later tiles see earlier output.
- **How it could be settled** — A console probe that draws a texture taken from tiles of the same render, and one that writes a texture at a known delay after the start-render write. The render duration (U-5228) is needed first.
- **Current implementation choice** — The input is a snapshot, and the output goes to a separate copy of texture memory. No tile sees a change made during the render. `top_pvr2::series` gives a render tile by tile, so that a machine can stop between two tiles. Strip buffers are not modelled.
