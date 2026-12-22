---
system: pcfx
component: "HuC6273 command timing and interrupts"
question: "What are command, macro, sprite and clear latencies and contention rules, and on which cycles do busy flags and swap boundaries change?"
impact: medium
impact_note: "speed of card titles."
filed_from: "[PC-FXGA feasibility](../research/pcfx-fxga-feasibility.md) report (S-FX-GA #668) on 2026-12-21"
---
# U-1756 — HuC6273 command timing and interrupts

## Question

What are command, macro, sprite and clear latencies and contention rules, and on which cycles do busy flags and swap boundaries change?

## Why it matters

Polling and draw ordering depend on elapsed machine time.

## What the references say

The manual documents interrupt causes, mask and clear behavior, clocked display events, swap/clear fences, restart delays and approximate throughput. It names Vblank and Vsync in different swap descriptions. Exact FIFO threshold re-arming, macro completion relative to downstream work, overlapping sprite starts, and hidden-clear validity sequencing need measurement. PCFXemu fits lit-vertex cost and posts status without asserting the board interrupt.

The [Aurora specification](../../crates/top-huc6273/src/lib.rs) identifies the sources and confidence levels.

## How it could be settled

Trace IRQ and busy observations against a card timer, including command macros around FIFO thresholds, sprite start during a swap and hidden-clear frames.

## Current implementation choice

The front end consumes one command halfword and can enqueue one macro halfword
per V810 cycle when their engines can advance. FIFO causes latch on threshold
entry. CMDONE asserts on the final insertion into the FIFO. Primitive setup
uses the documented reference estimates of 215 unlit or 240 lit cycles per
new vertex. Drawing effects are committed when dispatched, with their estimated
work cost fencing later operations and delaying readback completion. An SCT
start while another list is active leaves the active list running. A raster hit
from Hsync follows HSY by three cycles. An immediate write-created comparator
match asserts in the write cycle. Vertical software swaps use Vsync and
automatic swaps use the Vblank-start divider. The TE diagnostics report the
modeled queue and work state, pending hardware microcode and file-bank traces.

The drawing engines return deterministic cycle estimates from the documented throughput. A sprite step advances one phase or one output sample. Scan-out presents the stored word before clearing enabled upper-plane bits. A back-buffer pixel with both validity bits clear compares against the clear Z value. The drawing engine accepts separate Hblank, Vsync, and automatic frame-sync triggers.
