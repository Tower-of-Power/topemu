---
system: saturn
component: "CD block authentication"
question: "Which results does the CD block return for each disc type when it is asked to authenticate a disc?"
impact: medium
impact_note: "boot of discs and of audio CDs"
filed_from: "[CD block](../../crates/top-cdblock/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4863 — Results of the CD block authentication commands

- **Question** — Which value does the result command return for no disc, an audio disc, a data disc without the security ring and an original disc? How long does the check take, and which commands are refused before it?
- **Why it matters** — The boot ROM chooses between the game start, the audio player and an error from this value.
- **What the references say** — No public manual describes these commands. Public hardware write-ups describe the ring on the disc and that the block checks it (community level).
- **How it could be settled** — The reference emulator first (plan ticket R-10); then a console with each type of disc.
- **Current implementation choice** — The crate keeps one flag, passed or not, and runs no command yet.
