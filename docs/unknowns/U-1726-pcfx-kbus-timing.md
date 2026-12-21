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
