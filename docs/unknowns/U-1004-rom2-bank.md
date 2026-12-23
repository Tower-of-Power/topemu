---
system: tdo
component: "Kanji bank population and ROM switching"
question: "Which Japanese board revisions fit ROM2, and how do bank select, absent ROM and Anvil's high ROM window behave?"
impact: high
impact_note: "determines which firmware/board combinations can read Japanese fonts and resume in the correct bank"
filed_from: "[board spec](../../crates/top-machine-tdo/src/board.rs) for #433"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1004 — Kanji bank population and ROM switching

- **Question** — Which Japanese board revisions fit ROM2, and how do bank select, absent ROM and Anvil's high ROM window behave?
- **Why it matters** — Determines which firmware/board combinations can read Japanese fonts and resume in the correct bank.
- **What the references say** — The Portfolio header assigns ADBIO bit 2 to the alternate ROM (official). Opera and MAME agree on bank selection but read absent ROM2 differently. MAME's TRY ROM2 is a substitute and its early-JP FZ-10 pairing is provisional. The FZ-10E startup leads to a high ROM alias (single-source). Pinned citations are in the [board spec](../../crates/top-machine-tdo/src/board.rs).
- **How it could be settled** — Catalogue companion ROMs by length and hash on identified specimens. Observe both apertures and ROM selects before and after the direction/output change and a plain warm reset.
- **Current implementation choice** — The board module is a documentation stub. Use the documented bank select for confirmed bank pairs. Keep uncertain pairings and high-alias scope as board-specific evidence gaps.
