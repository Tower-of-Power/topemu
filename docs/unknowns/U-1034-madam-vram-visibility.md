---
system: tdo
component: "VRAM visibility"
question: "Which value reaches RAM readers and the serial latch on a coincident write and transfer?"
impact: high
filed_from: "[MADAM spec](../../crates/top-madam/src/lib.rs) (issue #439)"
---
# U-1034 — RAM write and SAM/CPU/DMA visibility edges

- **Question** — Which value reaches RAM readers and the serial latch on a coincident write and transfer?
- **Why it matters** — A late CEL or SPORT write must affect the correct field, CPU read and DMA consumer.
- **What the references say** — FZ-1 Technical Guide §3-1-3 separates random RAM and serial output. Opera Hardware Specification §§3.1 and 3.21 separates transfer and write cycles. The pin establishes no measured same-edge winner. The period material is official design or board evidence. Emulator-only details are single-source behavior pending a board trace. See the [MADAM spec](../../crates/top-madam/src/lib.rs) for section and line citations. [Opera hardware specification](https://3dodev.com/_media/documentation/hardware/opera/opera_-_specification_1993-08-18_.pdf), [pinned Opera](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2/libopera), [pinned MAME](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663/src/mame/misc).
- **How it could be settled** — Write a tagged word with CEL, CPU and SPORT just before, during and after a VRAM serial transfer, and observe serial, CPU and DMA readers. Re-run each ordering on Green and Anvil.
- **Current implementation choice** — Treat committed RAM and data already latched into SAM as separate state. Leave same-edge priority unresolved. The crate currently contains the specification only.
