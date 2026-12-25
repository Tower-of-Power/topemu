---
system: dc
component: "PowerVR2 renderer"
question: "Which pixels on an edge belong to a triangle, and what does the comparison with FPU_PERP_VAL do?"
impact: high
impact_note: "seams and double blending along shared edges; the GPU renderer must cover the same pixels"
filed_from: "[triangle setup](../../crates/top-pvr2/src/setup.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5238 — PowerVR2: coverage of edges and perpendicular triangles

- **Question** — Does a pixel whose sampling point lies exactly on an edge that two triangles share belong to both, or does a rule give it to one? Which triangles does the chip drop with `FPU_PERP_VAL`: those whose determinant is below the value, and in every culling mode?
- **Why it matters** — With blending, a pixel drawn twice along a shared edge is visible. Thin triangles seen from the side appear or vanish with the perpendicular test.
- **What the references say** — Sega, *Dreamcast / Dev.Box System Architecture*: the bug list (§9, CORE and TA, number 25) says that a gap next to an edge just before the pixel centre is written twice, on some chip revisions. §8.4.2 calls `FPU_PERP_VAL` the comparison value for perpendicular polygons and gives no rule. `refsw-offline` counts edges as inside and does not use the register.
- **Current implementation choice** — `top_pvr2::setup` counts edges as inside, ignores `FPU_PERP_VAL` and drops only primitives without an area.
- **How it could be settled** — A console test that blends two triangles with a shared edge through pixel centres, and one that draws thin triangles with several values of the register.
