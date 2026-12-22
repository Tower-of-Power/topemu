---
system: a7800
component: address decode
question: "What answers in unassigned ranges, and does RAM mirror at `$2800`?"
impact: medium
impact_note: "expansion and cartridge RAM"
filed_from: "[Atari 7800 board specification](../../crates/top-core/src/a7800/board.rs) (S-A78-BUS #577) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1821 — Internally unassigned ranges and `$2800`

- **Question** — What answers at `$0240-$027F`, `$0340-$037F`, `$0400-$047F`, `$0500-$057F`, `$0600-$17FF` and `$2800-$3FFF`, and does base RAM mirror at `$2800`?
- **Why it matters** — Expansion hardware and some cartridges put RAM or registers there; a wrong mirror corrupts RAM or hides a cartridge.
- **What the references say** — The Software Guide and Dan Boris describe the RAM at `$2000` repeating upward, and js7800 mirrors `$2800-$2FFF`. A7800 says hardware tests found only page `$2700` at `$2800`, on some revisions and unreliably. The MiSTer core gives every unselected address to the cartridge. Pinned citations are in the [board spec](../../crates/top-core/src/a7800/board.rs).
- **How it could be settled** — Write distinct patterns to `$2000-$27FF` on several board revisions, read `$2800-$3FFF` with an empty slot, and probe the other ranges with a logic analyser on the cartridge port.
- **Current implementation choice** — No internal mirror: the addresses go to the cartridge and expansion, and read open bus when nothing answers.
