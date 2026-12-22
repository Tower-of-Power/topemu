---
system: sg1000 / sc3000
component: "SG / SC cartridge RAM wiring"
question: "Which physical RAM packs accompanied the sweep payloads?"
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0530 · Which physical RAM packs accompanied the sweep payloads?

**Question.** Which cartridge boards and RAM chip enables match the full hashes
in the SG/SC compatibility exceptions? In particular, do the SC cartridges
retain internal RAM above $C000 and does the Taiwanese Othello board mirror its
RAM at the same boundaries as the Japanese board?

**Evidence.** `S-SG-SYS` (`crates/top-cart/src/sms/mod.rs`)
documents the official SC BASIC RAM layouts and records single-source SG
wiring for Othello, The Castle, and Dahjee A/B. The [C-SG no-picture
report](archived source)
and the black,
silent
and apparent-stall
reports contain the affected hashes. The headless follow-up compared those
hashes with the same scripted contacts, changing the machine or cart profile.
Dahjee A restored PSG output or preserved an enabled display through startup.
Dahjee B restored video or pad polling for a separate group. SC profiles
with RAM beyond $8800 let the affected software reach a picture, with both
III A and III B booting in the probe. These software observations establish
compatibility with the chosen maps. Physical board identity and aliasing
remain unknown.

**Current choice.** Apply the compatible existing board profile to each
verified hash under [A-SG](../adr/0015-sms-gg-family.md#system-resolution-board-resolution-and-persistence).
Use III B for the two Level III hashes based on the RAM-disable experiment
for one Level III pack reported in S-SG-SYS. Choose III A for the other SC
hashes to retain main-board RAM where both profiles behaved similarly. Keep
manual board selection and manifest wiring ahead of these defaults. The
resolver uses the selected SG or SC family and the entire payload hash.

**How to settle it.** Match each hash to an identified physical cartridge
and trace chip enables and aliases across the added RAM and the upper work
RAM.
