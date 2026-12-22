---
system: tdo
component: "CEL list traversal"
question: "Which header and optional words take effect with SKIP, a zero next pointer or address wrap?"
impact: medium
filed_from: "[MADAM spec](../../crates/top-madam/src/lib.rs) (issue #439)"
---
# U-1028 — CEL list edge cases and skipped state

- **Question** — Which header and optional words take effect with SKIP, a zero next pointer or address wrap?
- **Why it matters** — Skipped or linked CELs can change state inherited by the next drawable CCB.
- **What the references say** — Opera Hardware Specification §3.6.2.1 specifies mandatory header reads and suppression of the XY update under SKIP. Opera opera_madam.c:1216–1418 still services optional words and stops when the next address is zero. The hardware documents describe no extra HEAD or MARKER flags. The period material is official design or board evidence. Emulator-only details are single-source behavior pending a board trace. See the [MADAM spec](../../crates/top-madam/src/lib.rs) for section and line citations. [Opera hardware specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf), [pinned Opera](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2/libopera), [pinned MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc).
- **How it could be settled** — Use paired synthetic CCBs that differ only in SKIP, optional state, address wrap or LAST. Observe the first drawable CEL and DMA stack readback. Run malformed cases with a reset fixture.
- **Current implementation choice** — Use the vendor pointer base and header order with the reference fallback on unmeasured skip/zero cases. The crate currently contains the specification only.
