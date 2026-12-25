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
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) gives the connector and the bank select lines. the archived homebrew developer documentation (Gust) (chapter 10, `single-source`) describes the standard 2 KiB banks and their mirror, boards that decode A10 with 3 KiB banks, a 4 KiB board whose ROM can also be read as data while port 1 b1 is high, and boards that latch D0–D2 on an external-RAM write to `$80–$FF`, applied while port 1 b0 is low. The bank seen while b0 is high, and the file order of banks for each size, are not stated. The cartridge boards of [MAME](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/bus/odyssey2) take bank n at n times the bank size. The A10-decoding board exists as 3 KiB banks and as 4 KiB banks with an unused first KiB. The latched board takes the bank from a write to `$80–$FF` with RAM selected, enabled by port 1 bit 0 low.
- **How it could be settled** — Hash-identified dumps booted against the reference emulator; the reference's documentation of its file formats.
- **Current implementation choice** — All five boards as in the reference (`Board` in `crates/top-odyssey2/src/cartridge.rs`). The dumps whose board the length does not tell are listed by hash in `crates/top-content/src/odyssey2.rs`. A 12 KiB dump of unknown identity is taken as the latched board, because the reference's list has two of those and one A10-decoding dump of that length.
