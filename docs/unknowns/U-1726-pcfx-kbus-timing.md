---
system: pcfx
component: "KING K-BUS timing"
question: "What is the exact request-to-grant, visibility and CPU WAIT timing for each KRAM client?"
impact: high
impact_note: "Read-after-write, mixed graphics and streaming transfers can encounter different memory contents within one raster."
filed_from: "[KING specification](../../crates/top-huc6272/src/lib.rs) for #655"
---
# U-1726 — KING K-BUS timing

**Question**

What is the exact request-to-grant, visibility and CPU WAIT timing for each KRAM client?

**Why it matters**

Read-after-write, mixed graphics and streaming transfers can encounter different memory contents within one raster.

**What the references say**

The Hudson manual defines priority and five refreshes in HBlank. The FE_game lab most often saw roughly 566 ns per dense word in blank and a stall even on R38 behind a write. One DIAG12 measurement was faster. PCFXemu's scheduler parameters are fits. See the numbered evidence and confidence in the [KING specification](../../crates/top-huc6272/src/lib.rs).

**How it could be settled**

Sweep one write or read relative to HSYNC and K-BUS slots, vary bank and BG occupancy, and capture bus grants and wait pulses against the first observer of data.

**Current implementation choice**

Use the documented arbitration and explicit pending transactions. Treat measured loop costs as bounds for the stated programs, with the precise service phase open.

Part A uses one service opportunity per bank per four V810 clocks. BG
fetch starts in blanking 48 clocks before active pixels to prime its
two-slot BAT dependency and an eight-pixel group. The first five dot
opportunities after active picture are reserved for refresh in both
banks. HBlank-only SoundBox requests and the other clients use the
remaining slots in priority order. These phases are deterministic
implementation choices within the open timing question.

The board composition evaluates the BG and Rainbow reads at the line latch
and fetches SoundBox words on the nibble tick. Its CPU and real SCSI DMA
requests use the four-clock grid from the encoder's line start. The
comparator uses the separate encoder raster edge. ADR-0037 records these
scheduling choices and their state identity.
