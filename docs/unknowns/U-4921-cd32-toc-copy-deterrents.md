---
system: cd32
component: "Disc copy deterrents"
question: "Which table-of-contents features do titles read to detect a copy, and what must the drive report for them?"
impact: low
impact_note: "a few titles may refuse to start"
filed_from: "[CD32 research note](../research/cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4921 — Copy deterrents in the table of contents

- **Question** — Some discs are said to carry oversized or dummy tracks. It is not known what the software reads back, or how the drive answers when a track runs past the end of the disc.
- **Why it matters** — A drive model that corrects such a table, or an image format that drops it, would make the title fail.
- **What the references say** — One secondary source mentions the practice without details.
- **How it could be settled** — Inspect the tables of contents of images in the compatibility set, by hash, once the drive model runs.
- **Current implementation choice** — None. `top-disc` passes the table of contents through unchanged.
