---
system: zeebo
component: "Firmware"
question: "Which system software versions shipped, with which hashes, and which hardware revisions exist?"
impact: low
impact_note: "only a low-level machine needs firmware; the replacement shell does not"
filed_from: "[hardware research](../research/zeebo/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5451 — Firmware: system software identities

- **Question** — Which system software versions shipped, with which hashes, and which hardware revisions exist?
- **Why it matters** — Only a low-level machine needs firmware; the replacement shell does not.
- **What the references say** — The developer guide covers software version 1.0. No image was handled in this session.
- **How it could be settled** — A survey of system software images; hashes only.
- **Current implementation choice** — No firmware is required or recognised.
