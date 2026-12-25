---
system: dc
component: "Boot ROM"
question: "What are the SHA-1 values of the boot ROM revisions other than 1.01d, and how do they differ?"
impact: low
impact_note: "the common revision is identified; the others are not in the list"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5281 — Boot ROM: revisions other than 1.01d

- **Question** — Secondary sources name the retail boot ROM revisions 1.004, 1.01c, 1.01d, 1.01e and 1.022. Open are the SHA-1 values of all but 1.01d, and the behaviour differences that matter (the last revision does not boot MIL-CD discs).
- **Why it matters** — The boot ROM is required (decision D11) and identified only by hash.
- **What the references say** — Revision names are consensus among secondary sources.
- **Answered for 1.01d** (2026-12-25, read from an image of it) — The firmware pool has this revision: 2,097,152 bytes, SHA-1 `8951d1bb219ab2ff8583033d2119c899cc81f18c`. The image names its revision in the text at offset `7B0`.
- **How it could be settled** — Adding images of the other revisions to the firmware pool. A hash is pinned only from a file identified there.
- **Current implementation choice** — `crates/top-dc/src/firmware.rs` lists 1.01d only.
