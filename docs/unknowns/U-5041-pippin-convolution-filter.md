---
system: pippin
component: "Pippin video"
question: "What are the weights of the convolution filter on interlaced output, which depths use it, and how is it switched?"
impact: medium
impact_note: "the television picture"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5041 — Convolution filter

- **Question** — What are the weights of the convolution filter on interlaced output, which depths use it, and how is it switched?
- **Why it matters** — The television picture.
- **What the references say** — Apple documentation of the period describes a vertical filter against flicker. The weights were not re-read.
- **How it could be settled** — Research ticket R-DOCS; a patent search for the filter.
- **Current implementation choice** — Not implemented. Only the progressive frame is produced.
