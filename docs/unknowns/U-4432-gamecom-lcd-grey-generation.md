---
system: gamecom
component: "SM8521 LCD"
question: "Does the panel hold each of the four grey levels steady, or does the controller make the middle levels by switching pixels between frames?"
impact: low
impact_note: "appearance only: grey tone, flicker and contrast range"
filed_from: "[Game.com research note](../research/gamecom/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4432 — How the grey levels are made

- **Question** — Does the panel hold each of the four grey levels steady, or does the controller make the middle levels by switching pixels between frames?
- **Why it matters** — It decides whether a program that changes pixels quickly sees extra shades, and how the contrast wheel changes the picture.
- **What the references say** — Three disagreements remain open between the data sheet and the reference emulator (issue #4346):
  1. **Gradation polarity (`LCC` bits 5..4 `GRAD1..0`).** Sharp's SM8521 data sheet (`official`, SHA-1 `ddc2db232633a036daf5c2937f2ec6a848435a94`, p. 37) names five levels `White, Gray3, Gray2, Gray1, Black` and maps pixel `00b` to **Black** and `11b` to **White**: `GRAD=00` `[Black, Gray1, Gray2, White]`, `GRAD=01` `[Black, Gray1, Gray3, White]`, `GRAD=10` reserved, `GRAD=11` `[Black, Gray2, Gray3, White]`. MAME (`single-source (MAME)`, commit `43299ee947b34307404b8c726a19cefd1357d1ad`, `src/mame/tiger/gamecom.cpp:235..242` with pen 0 = Black through pen 4 = White, and `src/mame/tiger/gamecom_v.cpp:14..64`) maps pixel `00b` to pen 4 (White) and `11b` to pen 0 (Black) — the exact complement of every entry (`GRAD=00` `[White, Gray3, Gray2, Black]`, `GRAD=01`/`10` `[White, Gray3, Gray1, Black]`, `GRAD=11` `[White, Gray2, Gray1, Black]`) — and fills pen 0 (Black) when display is off.
  2. **`NORWH` (`LCC` bit 0).** Sharp's SM8521 data sheet (`official`, p. 37) defines `0` as normal white and `1` as normal black. MAME (`single-source (MAME)`, `gamecom_v.cpp:14..64`) ignores bit 0.
  3. **Interframe modulation.** Sharp's SM8521 data sheet (`official`, p. 2) describes the 4-gradation output as "interframe elimination". MAME models steady palette indices with no temporal modulation.
- **How it could be settled** — Photodiode or high-speed video of a console showing all four pixel values across `GRAD` settings and both `NORWH` values, at several positions of the contrast wheel, plus confirmation of whether the external LCD driver inverts the SM8521 outputs.
- **Current implementation choice** — `LcdControl::levels` in `crates/top-sm8521/src/lcd.rs` keeps the MAME baseline polarity (`0` lightest, `4` darkest; display off fills `4`) and steady levels with no modulation, because the disagreement is not decidable without hardware or panel-wiring evidence (issue #4346). It already inverts the four levels when `NORWH` bit 0 (`NORMALLY_BLACK`) is set (`official`, p. 37; MAME ignores bit 0). Tint and contrast belong to the presentation layer.
