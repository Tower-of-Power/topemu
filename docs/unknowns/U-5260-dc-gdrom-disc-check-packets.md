---
system: dc
component: "GD-ROM drive"
question: "Which data does the drive return for the second packet of the disc check, and what do the parameters of the two packets mean?"
impact: low
impact_note: "the boot ROM starts a disc without the real data; a program that looks at it would fail"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5260 — GD-ROM drive: the disc check packets

- **Question** — The 1012 bytes that a drive returns for packet code `71`, whether they depend on the disc or on the drive, and the meaning of byte 1 of both packets, `1F` when the boot ROM sends them.
- **Why it matters** — The data may prove something about the disc or the drive. No program is known that looks at it.
- **What the references say** — Sega's packet specification (version 1.30, read in full on 2026-12-24) does not list these codes. Flycast sends no data for `70`. For `71` it sends a recorded table of 1012 bytes, whose meaning its authors say they do not know, and then shows the drive in pause for a GD-ROM or CD-ROM XA disc and in standby for any other.
- **What was observed** — The boot ROM (revision 1.01d, SHA-1 in the boot ROM list of `top-dc`) accepts 1012 zeros: it goes on to the tables of contents and shows the licence screen of a retail disc (2026-12-25). This says what the ROM needs, not what a drive returns.
- **How it could be settled** — A bus capture from a console with several discs.
- **Current implementation choice** — `top-gdrom` ends `70` without data, answers `71` with 1012 zeros, and leaves the drive in the state that Flycast shows.
