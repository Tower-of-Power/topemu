---
system: ngage
component: "E32 image format"
question: "Is the recalled 0x7C-byte first-generation E32 header, and the import, relocation and export layouts, correct in every field?"
impact: high
impact_note: "the loader and the import census"
filed_from: "[N-Gage research](../research/ngage/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5320 — E32 image format

- **Question** — Is the recalled 0x7C-byte first-generation E32 header, and the import, relocation and export layouts, correct in every field?
- **Why it matters** — The loader and the import census.
- **What the references say** — A 2005 article excerpt confirms the header size and two CPU values. The full layout in the research note is recalled, not read from a document in the research session.
- **How it could be settled** — Check against the conversion tool's documentation and against sample images identified by hash: every file offset in the header must land on the section it names, and the header checksums must verify.
- **Current implementation choice** — The structures in the loader crate carry the recalled layout and say so; the parser rejects an image whose offsets are inconsistent.
