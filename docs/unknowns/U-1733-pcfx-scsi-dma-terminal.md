---
system: pcfx
component: "KING SCSI DMA and PIO"
question: "When do count, END, and KRAM visibility change relative to the final handshake, and why can interrupted PIO reads wedge?"
impact: high
impact_note: "BIOS and game paths alternate bounded DMA chunks and phase-driven completion. PIO failures can leave retry loops stuck."
filed_from: "[KING specification](../../crates/top-huc6272/src/lib.rs) for #655"
---
# U-1733 — KING SCSI DMA and PIO

**Question**

When do count, END, and KRAM visibility change relative to the final handshake, and why can interrupted PIO reads wedge?

**Why it matters**

BIOS and game paths alternate bounded DMA chunks and phase-driven completion. PIO failures can leave retry loops stuck.

**What the references say**

Hudson documents per-byte counting and zero as 256 KiB. Mednafen subtracts two per pair and stops the auto-ACK path outside DATA IN. PCFXemu reports console PIO recovery only after reset in its failed case. Its real-DMA trailing-handshake model is opt-in and unconfirmed. See the numbered evidence and confidence in the [KING specification](../../crates/top-huc6272/src/lib.rs).

**How it could be settled**

Record count, END, ACK/REQ, phase and memory on one-word, exact-length, short and zero-count transfers. Independently vary timer IRQ operation in a repeated PIO workload.

**Current implementation choice**

Use documented per-byte counting, little-endian pairs and an independent phase IRQ. The first byte is acknowledged when latched. KING holds back the second ACK until the paired KRAM write is granted, then decrements the final byte and latches END if the count reaches zero. The timing of this ACK relative to KRAM visibility on the console still needs a capture.
