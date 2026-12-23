---
system: dc
component: "Boot ROM"
question: "Which boot ROM revisions does the first version accept, and what are their SHA-1 values?"
impact: high
impact_note: "no milestone can be checked without a pinned boot ROM"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5281 — Boot ROM: accepted revisions and hashes

- **Question** — The list of retail boot ROM revisions to accept (secondary sources name 1.004, 1.01c, 1.01d, 1.01e and 1.022), their SHA-1 values, and the behaviour differences that matter (the last revision does not boot MIL-CD discs).
- **Why it matters** — The boot ROM is required (decision D11) and identified only by hash.
- **What the references say** — Revision names are consensus among secondary sources. No hash is recorded here: the project's firmware pool has no entry for this console yet, and a hash is pinned only from a file identified in the pool.
- **How it could be settled** — Adding the files to the firmware pool and recording their hashes in its manifest.
- **Current implementation choice** — None. No hash constant exists in the code.
