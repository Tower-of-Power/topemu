---
system: gba
component: "Direct Sound gain/control when master is off"
question: "Which Direct Sound control bits are cleared by the falling master-enable edge?"
impact: unrated
filed_from: "[GBA sound specification](../../crates/top-core/src/gba/sound.rs) (S-GBA-SOUND #470)"
---
# U-2648 — Direct Sound gain/control when master is off

**Question.** Which Direct Sound control bits are cleared by the falling master-enable edge?

**Why it matters.** A program can restore sound using its previous gains or can initialize them before enabling sound.

**What the references say.** The existing #462 contract clears SOUNDCNT_H[7:0]. Pinned NanoBoyAdvance and Mesen2 retain those bits (consensus). GBATEK describes H as writable during master-off but gives no explicit low-byte reset value.

**How it could be settled.** Write distinct gains, routing and selects, toggle X.7 off and read H. Repeat with writes during the off interval.

**Current implementation choice.** Retain the #462 low-byte reset contract and preserve the high-byte routing and timer selections. Accept new H writes while off.

Reference revisions and line numbers are in the [sound spec](../../crates/top-core/src/gba/sound.rs) and [native PSG spec](../../crates/top-gb-apu/src/lib.rs).
