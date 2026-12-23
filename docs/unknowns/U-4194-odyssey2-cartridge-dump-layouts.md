---
system: odyssey2
component: "Console board"
question: "In which order do dump files store the banks for each size, and how exactly do the data-readable 4 KiB board and the latched 12 and 16 KiB boards decode?"
impact: medium
impact_note: "every multi-bank title and the late European releases"
filed_from: "[board specification](../../crates/top-odyssey2/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4194 — Cartridge dump layouts and latched boards

- **Question** — In which order do dump files store the banks for each size, and how exactly do the data-readable 4 KiB board and the latched 12 and 16 KiB boards decode?
- **Why it matters** — The console starts in the highest bank because all port lines are high after reset. A dump stored in the other order starts in the wrong bank.
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) gives the connector and the bank select lines. the archived homebrew developer documentation (Gust) (chapter 10, `single-source`) describes the standard 2 KiB banks and their mirror, boards that decode A10 with 3 KiB banks, a 4 KiB board whose ROM can also be read as data while port 1 b1 is high, and boards that latch D0–D2 on an external-RAM write to `$80–$FF`, applied while port 1 b0 is low. The bank seen while b0 is high, and the file order of banks for each size, are not stated.
- **How it could be settled** — Hash-identified dumps booted against the reference emulator; the reference's documentation of its file formats.
- **Current implementation choice** — `top-odyssey2` implements the two boards without a latch, chooses between them by dump length, and takes bank n at offset n × bank length.
