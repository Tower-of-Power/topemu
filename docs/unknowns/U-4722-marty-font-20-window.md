---
system: marty
component: "Memory"
question: "At which addresses does the console show the 20-dot font ROM?"
impact: low
impact_note: "software that draws with that font shows wrong characters"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4722 — Window of the 20-dot font

**Question** — At which addresses does the console show the 20-dot font ROM?

**Why it matters** — Software that reads that font directly would show wrong characters.

**What the references say** — One of the two mask ROMs holds the 512 KiB font. MAME (`ref: mame@938df4c2bfd607a4632619e2fa91a1e5145cda25:src/mame/fujitsu/fmtowns.cpp`) maps the whole of `F00000`–`F7FFFF` as font ROM. Geartowns, `fmtowns-tests` and Marty_MiSTer place the settings RAM at `F40000`, inside that range, and Geartowns places a second battery-backed memory at `F42000`.

**How it could be settled** — Read `F40000`–`F7FFFF` on a console and compare it with the mask ROM, or trace the operating system's font call.

**Current implementation choice** — The font is loaded when the user supplies it and answers at no address.
