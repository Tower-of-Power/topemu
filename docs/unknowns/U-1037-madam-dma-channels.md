---
system: tdo
component: "DMA channels"
question: "Which DMA bits are stored and when do reload, exhaustion and FIFO completion become visible?"
impact: high
filed_from: "[MADAM spec](../../crates/top-madam/src/lib.rs) (issue #439)"
---
# U-1037 — DMA register masks, reload and completion semantics

- **Question** — Which DMA bits are stored and when do reload, exhaustion and FIFO completion become visible?
- **Why it matters** — FIFO empty and last-RAM-beat distinctions affect audio refills and expansion completion.
- **What the references say** — Opera Hardware Addresses p. 17 and Opera Hardware Specification §3.18 define stack entries and standard looping. MAME 3do_madam.cpp:402–425 applies a narrower generic mask than the vendor map. Opera opera_clio.c:376–459 collapses XBUS DMA. The period material is official design or board evidence. Emulator-only details are single-source behavior pending a board trace. See the [MADAM spec](../../crates/top-madam/src/lib.rs) for section and line citations. [Opera hardware specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf), [pinned Opera](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2/libopera), [pinned MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc).
- **How it could be settled** — Trace one-beat, reload, negative count and FIFO-empty cases by channel and direction. Compare address readback, last RAM beat, CLIO pending and memory writeback across wrap.
- **Current implementation choice** — Follow documented channel-specific meanings and use the reference for unverified software-visible edge cases. The crate currently contains the specification only.
