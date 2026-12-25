---
system: zeebo
component: "Graphics core"
question: "Which rules does the Adreno 130 follow below the OpenGL ES specification: sub-pixel precision, fill rule details, the dither matrix, level-of-detail rounding, blend and 5:6:5 truncation order, texture decompression rounding, per-vertex fog precision?"
impact: high
impact_note: "pixel identity with the console; the definition of the exact software renderer"
filed_from: "[hardware research](../research/zeebo/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5431 — Graphics core: adreno rasterisation rules

- **Question** — Which rules does the Adreno 130 follow below the OpenGL ES specification: sub-pixel precision, fill rule details, the dither matrix, level-of-detail rounding, blend and 5:6:5 truncation order, texture decompression rounding, per-vertex fog precision?
- **Why it matters** — Pixel identity with the console; the definition of the exact software renderer.
- **What the references say** — The developer guide gives the buffer formats, the per-vertex fog, the filtering limits and a 32-bit pixel pipe. It gives no numeric rules. For the vendor's compressed textures, the vendor's own later encoder uses 5/8 and 3/8 weights, truncated; whether this core rounds the same way is not documented.
- **How it could be settled** — Frame captures from a console for a suite of probe scenes; vendor optimisation papers for the predecessor core, read as documentation.
- **Current implementation choice** — The exact renderer follows the specification text and states each choice the specification leaves open as a numbered rule in its header; identity is with our rules, not with the console.
