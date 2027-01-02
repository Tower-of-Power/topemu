---
system: arcade
component: "ZN picture rate"
question: "Which field lengths do the ZN games program, and how should a field of another length reach the host?"
impact: medium
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6009 — ZN picture rate

- **Question** — Which field lengths do the ZN games program, and how should a field of another length reach the host?
- **Why it matters** — The program sets the length of a field through the GPU: 263 lines when progressive, 262.5 lines when interlaced. The arcade session has one fixed refresh ratio for each game. When the two differ, the host now and then gets a field twice or misses one. With 262.5 lines against 263, that is one field in about 525.
- **What the references say** — The console model counts the lines as measured on the GPU (`top-psx-gpu`, `beam`). The comparison gives every ZN game one fixed screen of 60 Hz and no field length per game (`single-source`, MAME `src/mame/sony/zn.cpp`).
- **How it could be settled** — Run each set to its attract mode and log GP1(08) and the length of each field. On a board, measure the vertical sync.
- **Current implementation choice** — `zn1_capcom` gives one picture for each 263 lines. It is always the last complete field, never parts of two. A picture that follows the field of the GPU needs a new epoch of the saved state and comes later.
