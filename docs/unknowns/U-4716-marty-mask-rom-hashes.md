---
system: marty
component: "Firmware"
question: "Why do two catalogues give different SHA-1 values for the two 2 MiB mask ROMs?"
impact: low
impact_note: "a valid firmware dump is rejected"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4716 — Two hash pairs for the console's mask ROMs

**Question** — Why do two catalogues give different SHA-1 values for the two 2 MiB mask ROMs?

**Why it matters** — A valid firmware dump is rejected.

**What the references say** — The MAME ROM list and the RetroBIOS page give one pair each, for the same names and sizes. The split files of the Marty 2 agree between them. A different byte order would explain it, but nobody says so.

**How it could be settled** — Split both dumps and compare the SHA-1 of each part with the split set.

**Current implementation choice** — Each part is checked against the split set in either byte order. The digest of the whole file decides only for the 20-dot font, which no list gives a digest for on the console: with a digest outside both pairs, that font is named and not used, and the other parts still count. A file with a listed digest but no known part is named and not used.
