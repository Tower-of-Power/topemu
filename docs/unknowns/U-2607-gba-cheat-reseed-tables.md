---
system: gba
component: cheat encryption
question: "Can `DEADFACE` reseeding be decoded without the device firmware tables?"
impact: low
impact_note: "lists that change seeds are rejected."
filed_from: "[GBA cheat format spec](../../crates/top-cheats/src/gba.rs) (#633)"
---
# U-2607 — GBA cheat seed-change tables

**Question.** Can `DEADFACE` lines be decoded without the two 256-byte translation tables held in the GameShark / Action Replay firmware, and does the reseed order match on real devices?

**Why it matters.** Code lists whose master code changes the seeds cannot be decrypted.

**Evidence.** GBATEK (`gbatek.htm:6493-6509`, 6617) and mGBA describe the same construction from two tables that differ per generation (consensus). The tables are device dump data. See the [cheat format spec](../../crates/top-cheats/src/gba.rs).

**How to settle it.** The owner decides whether these firmware tables may be carried, or finds a source that derives them; then check a published reseeding master code against its raw form.

**Current choice.** Report `DEADFACE` as unsupported and reject the list.
