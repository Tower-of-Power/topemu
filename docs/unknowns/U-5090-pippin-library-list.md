---
system: pippin
component: "Pippin library"
question: "How many retail Pippin discs were released in total, and which discs by hash require a keyboard, pointer beyond AppleJack, or modem?"
impact: low
impact_note: "compatibility page input (P-10)"
filed_from: "[Pippin library note](../research/pippin/library.md) (issue #2878)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5090 — Pippin library count and per-disc peripheral needs

- **Question** — (a) What is the exact total count of officially released Apple Pippin CD-ROM discs across Atmark, @WORLD, and KMP 2000 (including regional revisions, bundles, and magazine hybrids)? (b) For the 71 catalogued discs outside the documented `BDB-*` bundle series, which hashes strictly require a keyboard, an external pointer/stylus (beyond the base AppleJack trackball), or a modem?
- **Why it matters** — Feeds the compatibility page (`P-10`) and accurate default peripheral profiles when launching a disc.
- **What the references say** — [library.md](../research/pippin/library.md) catalogues **90 unique CHD SHA-1 hashes** from 88 entries in MAME's CC0-1.0 `hash/pippin.xml` (`43299ee947b34307404b8c726a19cefd1357d1ad`), while secondary hardware/database summaries estimate ~100–110 total commercial + utility/educational releases worldwide (`secondary`). Of the 90 hashes, 19 carry `BDB-*` bundle/system serials whose modem/keyboard role can be categorized from public bundle listings (`secondary`). The remaining 71 hashes (30 `BDE-*`, 24 `BDS-*`, 3 `MUJ-*`, 2 `PEASE*`, 7 other numeric codes, 5 unspecified) lack hash-keyed public peripheral requirement tables. Note also that MAME `hash/pippin.xml` records **CHD SHA-1**, not raw Mode 1 ISO/BIN SHA-1.
- **How it could be settled** — Cross-reference physical disc packaging/manuals and Redump raw-track hashes against the 90 MAME CHD entries, plus boot-testing discs under emulation once M-8 lands to confirm runtime keyboard/modem checks.
- **Current implementation choice** — `library.md` lists all 90 hashes without commercial title names, marking only documented `BDB-*` bundle serials for modem/keyboard needs and leaving the other 71 rows as `unknown` (with `AppleJack` trackball noted as base console pointer hardware).
