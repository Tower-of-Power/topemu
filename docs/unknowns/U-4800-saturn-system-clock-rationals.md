---
system: saturn
component: "Clock generator"
question: "What are the exact frequencies of the four Saturn system clocks, and how does the clock generator derive them?"
impact: medium
impact_note: "frame rate, audio and video drift over long sessions"
filed_from: "[board timing](../../crates/top-saturn/src/timing.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4800 — Exact rationals of the Saturn system clocks

- **Question** — Are the NTSC clocks exactly 315/11 MHz (352-dot mode) and that value times 61/65 (320-dot mode)? Are the PAL clocks exactly 1820 and 1708 times 15,625 Hz, or derived from the PAL colour crystal by a ratio that only approximates them?
- **Why it matters** — The ratio between the system clock and the independent audio crystal sets how video and sound drift, and the frame rate follows from it.
- **What the references say** — The SMPC User's Manual (ST-169-R1, p. 3) gives the rounded values 26.8741 and 28.6364 MHz for NTSC and 26.6875 and 28.4375 MHz for PAL, and says that the 320-dot clock is the one after power-on (official, rounded). The rationals in the crate are derived from the line length in clocks and the line rates of the two standards (derivation, not stated by Sega). The VDP1 User's Manual (ST-013-R3, p. 134) prints other values for the 320-dot modes: 26.8426 MHz for NTSC and 26.6564 MHz for PAL, which do not give the same line time as the 352-dot clocks with 1708 clocks per line.
- **How it could be settled** — The clock generator chip's datasheet or a schematic with its divider settings (research ticket R-03); a frequency counter on the system clock of a console of each standard.
- **Current implementation choice** — The derived rationals, as constants of the board, in one place.
