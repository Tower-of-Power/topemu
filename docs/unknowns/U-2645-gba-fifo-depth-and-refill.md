---
system: gba
component: "FIFO capacity and refill threshold"
question: "Does a fourth queued word still inhibit a request when its first byte is being played? What clears when software fills every writable slot?"
impact: unrated
filed_from: "[GBA sound specification](../../crates/top-core/src/gba/sound.rs) (S-GBA-SOUND #470)"
---
# U-2645 — FIFO capacity and refill threshold

**Question.** Does a fourth queued word still inhibit a request when its first byte is being played? What clears when software fills every writable slot?

**Why it matters.** Startup priming and the refill IRQ phase at sample buffer boundaries.

**What the references say.** GBATEK describes eight FIFO words and a refill at sixteen remaining bytes (single-source). NanoBoyAdvance and Mesen2 use seven queued words and a read pipe and request with at most three queued words before popping (consensus). Both clear the queue on overflow, with different pipe handling.

**How it could be settled.** Prime four numbered words and vary how many bytes remain in the pipe at a timer overflow. Timestamp DMA IRQs. Repeat with seven writes followed by an eighth and compare captured output.

**Current implementation choice.** Pre-pop queue comparator and seven writable words, with the read pipe as the eighth word. A write to a full queue clears the queue.

Reference revisions and line numbers are in the [sound spec](../../crates/top-core/src/gba/sound.rs) and [native PSG spec](../../crates/top-gb-apu/src/lib.rs).
