---
system: zeebo
component: "Preservation"
question: "Which titles were released in each region, in which versions, and which of them survive as verifiable copies (file list and hashes, provenance)?"
impact: high
impact_note: "scope of the compatibility work; what the importer must recognise"
filed_from: "[hardware research](../research/zeebo/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5450 — Preservation: library inventory

- **Question** — Which titles were released in each region, in which versions, and which of them survive as verifiable copies (file list and hashes, provenance)?
- **Why it matters** — Scope of the compatibility work; what the importer must recognise.
- **What the references say** — An encyclopedia article gives about 40 titles in Brazil by August 2010. Press coverage of the one running emulator implies copies of some titles exist. No public verifiable inventory was found.
- **How it could be settled** — Work with preservation groups; record hashes only.
- **Current implementation choice** — No title database ships. The importer accepts a directory that has the files of a BREW module and identifies it by the hash of its module binary and information file.
