---
system: odyssey2
component: "Achievement memory map"
question: "What do published RetroAchievements sets expect at $C0 to $13F, the upper half of an external RAM region that is twice as long as the console's RAM?"
impact: low
impact_note: "an achievement that reads the upper half would not trigger"
filed_from: "[Achievement memory maps](../../crates/top-session/src/achievements.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4205 — Upper half of the external RAM region for achievements

- **Question** — What do published RetroAchievements sets expect at $C0 to $13F, the upper half of an external RAM region that is twice as long as the console's RAM?
- **Why it matters** — Achievements read memory through the flat map of `rcheevos`. A set that uses an address we leave unmapped does not trigger.
- **What the references say** — `rcheevos` v12.5.0 (`consoleinfo.c`, console 23) gives 64 bytes of internal RAM at $00 and 256 bytes of external RAM at $40, and calls the addresses virtual. The console has 128 bytes, at external addresses $00 to $7F ([family specification](../../crates/top-odyssey2/src/lib.rs)). What a read of the other half returns on the board is U-4192. The core that the published sets were made with was not read.
- **How it could be settled** — Search the published sets of console 23 for an address of $C0 or more, or read how that core fills the region.
- **Current implementation choice** — $C0 to $13F is unmapped. The desktop's copy of the map holds zeros there.
