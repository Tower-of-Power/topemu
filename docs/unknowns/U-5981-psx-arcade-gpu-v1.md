---
system: arcade
component: "CXD8538Q commands"
question: "How does the COH-100 GPU select memory, flip display and cache modulated textures?"
impact: high
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5981 — CXD8538Q commands

- **Question** — How does the COH-100 GPU select memory, flip display and cache modulated textures?
- **Why it matters** — A retail revision can put the drawing area on the wrong rows throughout a frame.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. G 815–820,917–957 distinguishes v1 but leaves command arguments and cache uncertain. M 62–69,3166–3190,3265–3299 shifts the Y field. N 250–254 reports revision sensitivity.
- **How it could be settled** — On GP-11 and GP-13 issue isolated area, display-start and page commands. Draw an asymmetric grid and modify one texel between draws with and without a cache clear. Compare readback and ready times.
- **Current implementation choice** — No driver yet. Keep a distinct v1 profile with the observed coordinate layout. Qualify the other operations before claiming GP-11 support.
