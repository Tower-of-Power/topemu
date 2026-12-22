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

The drawing engines return deterministic cycle estimates from the documented throughput. A sprite step advances one phase or one output sample. Scan-out presents the stored word before clearing enabled upper-plane bits. A back-buffer pixel with both validity bits clear compares against the clear Z value. The drawing engine accepts separate Hblank, Vsync, and automatic frame-sync triggers.
