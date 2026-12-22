---
system: gba
component: "FIFO byte and halfword writes"
question: "Which lanes survive a byte or halfword store, and which register keeps those lanes across writes and ring wraps?"
impact: unrated
filed_from: "[GBA sound specification](../../crates/top-core/src/gba/sound.rs) (S-GBA-SOUND #470)"
---
# U-2646 — FIFO byte and halfword writes

**Question.** Which lanes survive a byte or halfword store, and which register keeps those lanes across writes and ring wraps?

**Why it matters.** CPU-driven sound and software that primes the FIFO with narrow stores.

**What the references say.** NanoBoyAdvance commits the modified write-slot word each time. Its halfword helper accepts only eight data bits. Mesen2 commits the updated contents of a separate write latch and retains both halfword bytes (each single-source).

**How it could be settled.** Write alternating byte and halfword values to different lanes across a ring wrap. Capture four popped bytes per store and repeat just after FIFO reset.

**Current implementation choice.** Use the NanoBoyAdvance narrow-store reference behavior provisionally, including halfword narrowing. Full 32-bit writes retain all four bytes.

Reference revisions and line numbers are in the [sound spec](../../crates/top-core/src/gba/sound.rs) and [native PSG spec](../../crates/top-gb-apu/src/lib.rs).
